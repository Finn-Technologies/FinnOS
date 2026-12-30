#ifdef __APPLE__
#define _DARWIN_C_SOURCE
#else
#define _POSIX_C_SOURCE 200809L
#endif

#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/types.h>
#include <sys/un.h>
#include <time.h>
#include <unistd.h>

#define WL_DISPLAY_ID 1u
#define SERVER_ID_BASE 0xff000000u
#define WIN_WIDTH 320
#define WIN_HEIGHT 200
#define MAX_OFFERS 32
#define MAX_MIMES 64
#define MAX_MIME_LEN 256
#define MAX_DESTROYED_SOURCES 64
#define MAX_RX_BYTES 131072
#define MAX_RX_FDS 128
#define MAX_PAYLOAD (1024 * 1024)
#define IO_TIMEOUT_MS 5000

struct offer {
    uint32_t id;
    size_t mime_count;
    char mimes[MAX_MIMES][MAX_MIME_LEN];
};

struct client {
    int fd;
    uint32_t next_id;

    uint8_t rx_buf[MAX_RX_BYTES];
    size_t rx_len;
    int rx_fds[MAX_RX_FDS];
    size_t rx_fd_count;

    uint32_t reg_id;
    uint32_t compositor_name, compositor_ver, compositor_id;
    uint32_t shm_name, shm_ver, shm_id;
    uint32_t xdg_name, xdg_ver, xdg_id;
    uint32_t seat_name, seat_ver, seat_id;
    uint32_t ddm_name, ddm_ver, ddm_id;
    uint32_t virtual_pointer_name, virtual_pointer_ver;
    uint32_t ime_name, ime_id, ime_serial;
    bool ime_active;

    uint32_t surface_id;
    uint32_t xdg_surface_id;
    uint32_t xdg_toplevel_id;
    uint32_t buffer_id;
    uint32_t keyboard_id;
    uint32_t data_device_id;

    uint32_t sync_cb_id;
    bool sync_done;
    bool mapped;
    bool closed;
    bool focused;
    uint32_t last_serial;

    struct offer offers[MAX_OFFERS];
    size_t offer_count;
    uint32_t current_offer;

    uint32_t active_source_id;
    uint8_t *source_payload;
    size_t source_payload_len;
    uint32_t cancelled_count;
    uint32_t send_count;
    bool hold_next;
    bool retire_next;
    int held_fd;

    uint32_t destroyed_sources[MAX_DESTROYED_SOURCES];
    size_t destroyed_source_count;
};

struct wire_buf {
    uint8_t data[4096];
    size_t len;
};

static int64_t monotonic_ms(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (int64_t)ts.tv_sec * 1000 + ts.tv_nsec / 1000000;
}

static void die(const char *msg) {
    fprintf(stderr, "clipboard-reader: %s\n", msg);
    exit(1);
}

static void die_errno(const char *msg) {
    fprintf(stderr, "clipboard-reader: %s: %s\n", msg, strerror(errno));
    exit(1);
}

static void set_cloexec(int fd) {
    int flags = fcntl(fd, F_GETFD);
    if (flags >= 0) {
        (void)fcntl(fd, F_SETFD, flags | FD_CLOEXEC);
    }
}

static void set_nonblock(int fd) {
    int flags = fcntl(fd, F_GETFL);
    if (flags >= 0) {
        (void)fcntl(fd, F_SETFL, flags | O_NONBLOCK);
    }
}

static uint32_t alloc_id(struct client *c) {
    uint32_t id = c->next_id++;
    if (id == 0 || id >= SERVER_ID_BASE) {
        die("client object ID space exhausted");
    }
    return id;
}

static void wb_init(struct wire_buf *wb, uint32_t obj_id, uint16_t opcode) {
    wb->len = 8;
    memcpy(wb->data, &obj_id, 4);
    uint32_t word1 = opcode;
    memcpy(wb->data + 4, &word1, 4);
}

static void wb_u32(struct wire_buf *wb, uint32_t v) {
    if (wb->len + 4 > sizeof(wb->data)) {
        die("wire buffer overflow");
    }
    memcpy(wb->data + wb->len, &v, 4);
    wb->len += 4;
}

static void wb_i32(struct wire_buf *wb, int32_t v) {
    wb_u32(wb, (uint32_t)v);
}

static void wb_str(struct wire_buf *wb, const char *s) {
    size_t slen = strlen(s) + 1;
    size_t padded = (slen + 3u) & ~3u;
    if (wb->len + 4 + padded > sizeof(wb->data)) {
        die("wire string overflow");
    }
    wb_u32(wb, (uint32_t)slen);
    memcpy(wb->data + wb->len, s, slen);
    if (padded > slen) {
        memset(wb->data + wb->len + slen, 0, padded - slen);
    }
    wb->len += padded;
}

static void wb_send(struct client *c, struct wire_buf *wb, const int *fds, size_t nfds) {
    uint32_t opcode = 0;
    memcpy(&opcode, wb->data + 4, 4);
    uint32_t word1 = ((uint32_t)wb->len << 16) | (opcode & 0xffffu);
    memcpy(wb->data + 4, &word1, 4);

    size_t offset = 0;
    bool sent_fds = false;
    while (offset < wb->len) {
        struct iovec iov = {
            .iov_base = wb->data + offset,
            .iov_len = wb->len - offset,
        };
        struct msghdr msg;
        memset(&msg, 0, sizeof(msg));
        msg.msg_iov = &iov;
        msg.msg_iovlen = 1;

        union {
            char buf[256];
            struct cmsghdr align;
        } ctrl;
        if (nfds > 0 && !sent_fds) {
            if (nfds > 4) {
                die("too many outgoing fds");
            }
            size_t need = CMSG_SPACE(sizeof(int) * nfds);
            if (need > sizeof(ctrl.buf)) {
                die("control buffer too small");
            }
            memset(&ctrl, 0, sizeof(ctrl));
            msg.msg_control = ctrl.buf;
            msg.msg_controllen = need;
            struct cmsghdr *cm = CMSG_FIRSTHDR(&msg);
            cm->cmsg_level = SOL_SOCKET;
            cm->cmsg_type = SCM_RIGHTS;
            cm->cmsg_len = CMSG_LEN(sizeof(int) * nfds);
            memcpy(CMSG_DATA(cm), fds, sizeof(int) * nfds);
        }

        int flags = 0;
#ifdef MSG_NOSIGNAL
        flags |= MSG_NOSIGNAL;
#endif
        ssize_t n = sendmsg(c->fd, &msg, flags);
        if (n < 0) {
            if (errno == EINTR) {
                continue;
            }
            if (errno == EAGAIN || errno == EWOULDBLOCK) {
                struct pollfd pfd = { .fd = c->fd, .events = POLLOUT };
                if (poll(&pfd, 1, IO_TIMEOUT_MS) <= 0) {
                    die("timeout sending Wayland message");
                }
                continue;
            }
            die_errno("sendmsg");
        }
        offset += (size_t)n;
        sent_fds = true;
    }
}

static int pop_rx_fd(struct client *c) {
    if (c->rx_fd_count == 0) {
        die("expected ancillary fd missing from Wayland event");
    }
    int fd = c->rx_fds[0];
    c->rx_fd_count--;
    if (c->rx_fd_count > 0) {
        memmove(c->rx_fds, c->rx_fds + 1, c->rx_fd_count * sizeof(int));
    }
    return fd;
}

static bool wl_recv_once(struct client *c) {
    if (c->rx_len >= sizeof(c->rx_buf)) {
        die("Wayland receive buffer full");
    }
    struct iovec iov = {
        .iov_base = c->rx_buf + c->rx_len,
        .iov_len = sizeof(c->rx_buf) - c->rx_len,
    };
    union {
        char buf[512];
        struct cmsghdr align;
    } ctrl;
    struct msghdr msg;
    memset(&msg, 0, sizeof(msg));
    msg.msg_iov = &iov;
    msg.msg_iovlen = 1;
    msg.msg_control = ctrl.buf;
    msg.msg_controllen = sizeof(ctrl.buf);

    int flags = 0;
#ifdef MSG_CMSG_CLOEXEC
    flags |= MSG_CMSG_CLOEXEC;
#endif
    ssize_t n = recvmsg(c->fd, &msg, flags);
    if (n < 0) {
        if (errno == EINTR || errno == EAGAIN || errno == EWOULDBLOCK) {
            return true;
        }
        die_errno("recvmsg");
    }
    if (n == 0) {
        return false;
    }
    if (msg.msg_flags & MSG_CTRUNC) {
        die("truncated Wayland control message");
    }
    c->rx_len += (size_t)n;
    for (struct cmsghdr *cm = CMSG_FIRSTHDR(&msg); cm != NULL; cm = CMSG_NXTHDR(&msg, cm)) {
        if (cm->cmsg_level == SOL_SOCKET && cm->cmsg_type == SCM_RIGHTS) {
            size_t hdr = CMSG_LEN(0);
            size_t payload = cm->cmsg_len >= hdr ? (size_t)(cm->cmsg_len - hdr) : 0;
            size_t count = payload / sizeof(int);
            for (size_t i = 0; i < count; i++) {
                int fd = -1;
                memcpy(&fd, CMSG_DATA(cm) + i * sizeof(int), sizeof(int));
                set_cloexec(fd);
                if (c->rx_fd_count >= MAX_RX_FDS) {
                    close(fd);
                    die("Wayland incoming fd queue overflow");
                }
                c->rx_fds[c->rx_fd_count++] = fd;
            }
        }
    }
    return true;
}

static bool read_u32(const uint8_t *p, size_t len, size_t *pos, uint32_t *out) {
    if (*pos + 4 > len) {
        return false;
    }
    memcpy(out, p + *pos, 4);
    *pos += 4;
    return true;
}

static bool read_str(const uint8_t *p, size_t len, size_t *pos, char *out, size_t out_cap) {
    uint32_t slen = 0;
    if (!read_u32(p, len, pos, &slen)) {
        return false;
    }
    if (slen == 0) {
        if (out_cap > 0) {
            out[0] = '\0';
        }
        return true;
    }
    size_t padded = ((size_t)slen + 3u) & ~3u;
    if (*pos + padded > len) {
        return false;
    }
    size_t copy = slen;
    if (copy > 0 && p[*pos + copy - 1] == '\0') {
        copy--;
    }
    if (out_cap > 0) {
        if (copy >= out_cap) {
            copy = out_cap - 1;
        }
        memcpy(out, p + *pos, copy);
        out[copy] = '\0';
    }
    *pos += padded;
    return true;
}

static struct offer *find_offer(struct client *c, uint32_t id) {
    for (size_t i = 0; i < c->offer_count; i++) {
        if (c->offers[i].id == id) {
            return &c->offers[i];
        }
    }
    return NULL;
}

static void send_offer_destroy(struct client *c, uint32_t offer_id) {
    struct wire_buf wb;
    wb_init(&wb, offer_id, 2);
    wb_send(c, &wb, NULL, 0);
}

static void remove_offer_at(struct client *c, size_t idx) {
    c->offer_count--;
    if (idx < c->offer_count) {
        memmove(&c->offers[idx], &c->offers[idx + 1],
                (c->offer_count - idx) * sizeof(c->offers[0]));
    }
}

static void track_destroyed_source(struct client *c, uint32_t id) {
    if (id == 0) {
        return;
    }
    if (c->destroyed_source_count >= MAX_DESTROYED_SOURCES) {
        memmove(c->destroyed_sources, c->destroyed_sources + 1,
                (MAX_DESTROYED_SOURCES - 1) * sizeof(uint32_t));
        c->destroyed_source_count = MAX_DESTROYED_SOURCES - 1;
    }
    c->destroyed_sources[c->destroyed_source_count++] = id;
}

static void retire_source(struct client *c) {
    if (c->active_source_id == 0) return;
    struct wire_buf wb;
    wb_init(&wb, c->active_source_id, 1); /* wl_data_source.destroy */
    wb_send(c, &wb, NULL, 0);
    track_destroyed_source(c, c->active_source_id);
    c->active_source_id = 0;
    c->retire_next = false;
    c->hold_next = false;
}

static bool is_destroyed_source(const struct client *c, uint32_t id) {
    for (size_t i = 0; i < c->destroyed_source_count; i++) {
        if (c->destroyed_sources[i] == id) {
            return true;
        }
    }
    return false;
}

static void forget_destroyed_source(struct client *c, uint32_t id) {
    for (size_t i = 0; i < c->destroyed_source_count; i++) {
        if (c->destroyed_sources[i] == id) {
            c->destroyed_source_count--;
            if (i < c->destroyed_source_count) {
                memmove(&c->destroyed_sources[i], &c->destroyed_sources[i + 1],
                        (c->destroyed_source_count - i) * sizeof(uint32_t));
            }
            return;
        }
    }
}

static int create_shm_file(size_t size) {
    const char *dir = getenv("XDG_RUNTIME_DIR");
    if (!dir || !dir[0]) {
        dir = "/tmp";
    }
    char path[512];
    int n = snprintf(path, sizeof(path), "%s/finn-clip-shm-XXXXXX", dir);
    if (n <= 0 || (size_t)n >= sizeof(path)) {
        die("SHM template path too long");
    }
    int fd = mkstemp(path);
    if (fd < 0) {
        die_errno("mkstemp");
    }
    set_cloexec(fd);
    (void)unlink(path);

    uint32_t row[WIN_WIDTH];
    for (size_t i = 0; i < WIN_WIDTH; i++) {
        row[i] = 0xffeef2f7u;
    }
    size_t written = 0;
    while (written < size) {
        size_t chunk = size - written;
        if (chunk > sizeof(row)) {
            chunk = sizeof(row);
        }
        ssize_t w = write(fd, row, chunk);
        if (w < 0) {
            if (errno == EINTR) {
                continue;
            }
            close(fd);
            die_errno("write shm");
        }
        written += (size_t)w;
    }
    if (lseek(fd, 0, SEEK_SET) < 0) {
        close(fd);
        die_errno("lseek shm");
    }
    return fd;
}

static void attach_initial_buffer(struct client *c) {
    int stride = WIN_WIDTH * 4;
    int size = stride * WIN_HEIGHT;
    int shm_fd = create_shm_file((size_t)size);
    uint32_t pool_id = alloc_id(c);
    c->buffer_id = alloc_id(c);

    struct wire_buf wb;
    wb_init(&wb, c->shm_id, 0); /* wl_shm.create_pool */
    wb_u32(&wb, pool_id);
    wb_i32(&wb, size);
    wb_send(c, &wb, &shm_fd, 1);
    close(shm_fd);

    wb_init(&wb, pool_id, 0); /* wl_shm_pool.create_buffer */
    wb_u32(&wb, c->buffer_id);
    wb_i32(&wb, 0);
    wb_i32(&wb, WIN_WIDTH);
    wb_i32(&wb, WIN_HEIGHT);
    wb_i32(&wb, stride);
    wb_u32(&wb, 0); /* ARGB8888 */
    wb_send(c, &wb, NULL, 0);

    wb_init(&wb, pool_id, 1); /* wl_shm_pool.destroy */
    wb_send(c, &wb, NULL, 0);

    wb_init(&wb, c->surface_id, 1); /* wl_surface.attach */
    wb_u32(&wb, c->buffer_id);
    wb_i32(&wb, 0);
    wb_i32(&wb, 0);
    wb_send(c, &wb, NULL, 0);

    wb_init(&wb, c->surface_id, 2); /* wl_surface.damage */
    wb_i32(&wb, 0);
    wb_i32(&wb, 0);
    wb_i32(&wb, WIN_WIDTH);
    wb_i32(&wb, WIN_HEIGHT);
    wb_send(c, &wb, NULL, 0);

    wb_init(&wb, c->surface_id, 6); /* wl_surface.commit */
    wb_send(c, &wb, NULL, 0);
    c->mapped = true;
}

static void write_all_fd(int fd, const uint8_t *buf, size_t len) {
    size_t off = 0;
    while (off < len) {
        ssize_t n = write(fd, buf + off, len - off);
        if (n < 0) {
            if (errno == EINTR) {
                continue;
            }
            break;
        }
        off += (size_t)n;
    }
}

static void dispatch_message(struct client *c, uint32_t obj_id, uint16_t opcode,
                             const uint8_t *payload, size_t plen) {
    size_t pos = 0;
    if (obj_id == WL_DISPLAY_ID) {
        if (opcode == 0) {
            uint32_t err_obj = 0, code = 0;
            char msg[512] = "";
            (void)read_u32(payload, plen, &pos, &err_obj);
            (void)read_u32(payload, plen, &pos, &code);
            (void)read_str(payload, plen, &pos, msg, sizeof(msg));
            fprintf(stderr, "clipboard-reader: wl_display error obj=%u code=%u msg=%s\n",
                    err_obj, code, msg);
            exit(1);
        } else if (opcode == 1) {
            uint32_t deleted = 0;
            if (read_u32(payload, plen, &pos, &deleted)) {
                forget_destroyed_source(c, deleted);
            }
        }
        return;
    }

    if (c->sync_cb_id != 0 && obj_id == c->sync_cb_id && opcode == 0) {
        c->sync_done = true;
        c->sync_cb_id = 0;
        return;
    }

    if (obj_id == c->reg_id && opcode == 0) {
        uint32_t name = 0, ver = 0;
        char iface[128] = "";
        if (!read_u32(payload, plen, &pos, &name) ||
            !read_str(payload, plen, &pos, iface, sizeof(iface)) ||
            !read_u32(payload, plen, &pos, &ver)) {
            return;
        }
        if (strcmp(iface, "wl_compositor") == 0) {
            c->compositor_name = name;
            c->compositor_ver = ver;
        } else if (strcmp(iface, "wl_shm") == 0) {
            c->shm_name = name;
            c->shm_ver = ver;
        } else if (strcmp(iface, "xdg_wm_base") == 0) {
            c->xdg_name = name;
            c->xdg_ver = ver;
        } else if (strcmp(iface, "wl_seat") == 0) {
            c->seat_name = name;
            c->seat_ver = ver;
        } else if (strcmp(iface, "wl_data_device_manager") == 0) {
            c->ddm_name = name;
            c->ddm_ver = ver;
        } else if (strcmp(iface, "zwlr_virtual_pointer_manager_v1") == 0) {
            c->virtual_pointer_name = name;
            c->virtual_pointer_ver = ver;
        } else if (strcmp(iface, "zwp_input_method_manager_v2") == 0 && ver >= 1) {
            c->ime_name = name;
        }
        return;
    }

    if (c->xdg_id != 0 && obj_id == c->xdg_id && opcode == 0) {
        uint32_t serial = 0;
        if (read_u32(payload, plen, &pos, &serial)) {
            struct wire_buf wb;
            wb_init(&wb, c->xdg_id, 3); /* xdg_wm_base.pong */
            wb_u32(&wb, serial);
            wb_send(c, &wb, NULL, 0);
        }
        return;
    }

    if (c->xdg_surface_id != 0 && obj_id == c->xdg_surface_id && opcode == 0) {
        uint32_t serial = 0;
        if (read_u32(payload, plen, &pos, &serial)) {
            struct wire_buf wb;
            wb_init(&wb, c->xdg_surface_id, 4); /* xdg_surface.ack_configure */
            wb_u32(&wb, serial);
            wb_send(c, &wb, NULL, 0);
            if (!c->mapped) {
                attach_initial_buffer(c);
            }
        }
        return;
    }

    if (c->xdg_toplevel_id != 0 && obj_id == c->xdg_toplevel_id && opcode == 1) {
        c->closed = true;
        return;
    }

    if (c->ime_id && obj_id == c->ime_id) {
        if (opcode == 0) c->ime_active = true;
        if (opcode == 1) c->ime_active = false;
        if (opcode == 5) c->ime_serial++; /* done */
        if (opcode == 6) die("headless seat input method unavailable");
        return;
    }
    if (c->seat_id != 0 && obj_id == c->seat_id && opcode == 0) {
        uint32_t caps = 0;
        if (read_u32(payload, plen, &pos, &caps) && (caps & 2u) && c->keyboard_id == 0) {
            c->keyboard_id = alloc_id(c);
            struct wire_buf wb;
            wb_init(&wb, c->seat_id, 1); /* wl_seat.get_keyboard */
            wb_u32(&wb, c->keyboard_id);
            wb_send(c, &wb, NULL, 0);
        }
        return;
    }

    if (c->keyboard_id != 0 && obj_id == c->keyboard_id) {
        uint32_t serial = 0;
        if (opcode == 0) {
            int fd = pop_rx_fd(c);
            close(fd);
        } else if (opcode == 1) {
            if (read_u32(payload, plen, &pos, &serial)) {
                c->last_serial = serial;
            }
            c->focused = true;
        } else if (opcode == 2) {
            c->focused = false;
        } else if (opcode == 3 || opcode == 4) {
            if (read_u32(payload, plen, &pos, &serial)) {
                c->last_serial = serial;
            }
        }
        return;
    }

    if (c->data_device_id != 0 && obj_id == c->data_device_id) {
        if (opcode == 0) {
            uint32_t offer_id = 0;
            if (!read_u32(payload, plen, &pos, &offer_id)) {
                return;
            }
            if (c->offer_count >= MAX_OFFERS) {
                for (size_t i = 0; i < c->offer_count; i++) {
                    if (c->offers[i].id != c->current_offer) {
                        send_offer_destroy(c, c->offers[i].id);
                        remove_offer_at(c, i);
                        break;
                    }
                }
            }
            if (c->offer_count < MAX_OFFERS) {
                struct offer *o = &c->offers[c->offer_count++];
                memset(o, 0, sizeof(*o));
                o->id = offer_id;
            }
        } else if (opcode == 5) {
            uint32_t offer_id = 0;
            if (!read_u32(payload, plen, &pos, &offer_id)) {
                return;
            }
            for (size_t i = 0; i < c->offer_count; ) {
                if (c->offers[i].id != offer_id) {
                    send_offer_destroy(c, c->offers[i].id);
                    remove_offer_at(c, i);
                } else {
                    i++;
                }
            }
            c->current_offer = offer_id;
        }
        return;
    }

    struct offer *offer = find_offer(c, obj_id);
    if (offer != NULL) {
        if (opcode == 0) {
            char mime[MAX_MIME_LEN] = "";
            if (read_str(payload, plen, &pos, mime, sizeof(mime)) &&
                offer->mime_count < MAX_MIMES) {
                memcpy(offer->mimes[offer->mime_count], mime, sizeof(mime));
                offer->mime_count++;
            }
        }
        return;
    }

    if ((c->active_source_id != 0 && obj_id == c->active_source_id) ||
        is_destroyed_source(c, obj_id)) {
        if (opcode == 1) {
            char mime[MAX_MIME_LEN] = "";
            (void)read_str(payload, plen, &pos, mime, sizeof(mime));
            int fd = pop_rx_fd(c);
            if (obj_id == c->active_source_id &&
                (strcmp(mime, "text/plain;charset=utf-8") == 0 ||
                 strcmp(mime, "text/plain") == 0)) {
                write_all_fd(fd, c->source_payload, c->source_payload_len);
                c->send_count++;
                /* Keep the transfer incomplete without blocking the seat. */
                if (c->hold_next) {
                    c->hold_next = false;
                    c->held_fd = fd;
                    return;
                }
                if (c->retire_next) {
                    /* Complete the reply before withdrawing the offer,
                     * as a single-use Wayland clipboard owner would. */
                    close(fd);
                    retire_source(c);
                    return;
                }
            }
            close(fd);
        } else if (opcode == 2 && obj_id == c->active_source_id) {
            c->cancelled_count++;
            retire_source(c);
        }
        return;
    }
}

static void wl_dispatch(struct client *c) {
    while (c->rx_len >= 8) {
        uint32_t obj_id = 0, word1 = 0;
        memcpy(&obj_id, c->rx_buf, 4);
        memcpy(&word1, c->rx_buf + 4, 4);
        uint16_t opcode = (uint16_t)(word1 & 0xffffu);
        size_t size = (size_t)(word1 >> 16);
        if (size < 8 || size > sizeof(c->rx_buf)) {
            die("malformed Wayland event header");
        }
        if (c->rx_len < size) {
            break;
        }
        uint8_t msg[4096];
        const uint8_t *payload = NULL;
        uint8_t *heap_payload = NULL;
        size_t plen = size - 8;
        if (plen <= sizeof(msg)) {
            if (plen > 0) {
                memcpy(msg, c->rx_buf + 8, plen);
            }
            payload = msg;
        } else {
            heap_payload = malloc(plen);
            if (!heap_payload) {
                die("out of memory");
            }
            memcpy(heap_payload, c->rx_buf + 8, plen);
            payload = heap_payload;
        }
        c->rx_len -= size;
        if (c->rx_len > 0) {
            memmove(c->rx_buf, c->rx_buf + size, c->rx_len);
        }
        dispatch_message(c, obj_id, opcode, payload, plen);
        free(heap_payload);
    }
}

static void wl_roundtrip(struct client *c) {
    c->sync_cb_id = alloc_id(c);
    c->sync_done = false;
    struct wire_buf wb;
    wb_init(&wb, WL_DISPLAY_ID, 0); /* wl_display.sync */
    wb_u32(&wb, c->sync_cb_id);
    wb_send(c, &wb, NULL, 0);

    int64_t deadline = monotonic_ms() + IO_TIMEOUT_MS;
    while (!c->sync_done) {
        wl_dispatch(c);
        if (c->sync_done) {
            break;
        }
        int64_t rem = deadline - monotonic_ms();
        if (rem <= 0) {
            die("Wayland sync roundtrip timed out");
        }
        struct pollfd pfd = { .fd = c->fd, .events = POLLIN };
        int rc = poll(&pfd, 1, (int)rem);
        if (rc < 0) {
            if (errno == EINTR) {
                continue;
            }
            die_errno("poll");
        }
        if (rc == 0) {
            die("Wayland sync roundtrip timed out");
        }
        if (!wl_recv_once(c)) {
            die("Wayland compositor disconnected during roundtrip");
        }
        wl_dispatch(c);
    }
}

static uint32_t bind_global(struct client *c, uint32_t name, const char *iface,
                            uint32_t advertised, uint32_t max_ver) {
    uint32_t ver = advertised < max_ver ? advertised : max_ver;
    uint32_t id = alloc_id(c);
    struct wire_buf wb;
    wb_init(&wb, c->reg_id, 0); /* wl_registry.bind */
    wb_u32(&wb, name);
    wb_str(&wb, iface);
    wb_u32(&wb, ver);
    wb_u32(&wb, id);
    wb_send(c, &wb, NULL, 0);
    return id;
}

static int hex_val(char ch) {
    if (ch >= '0' && ch <= '9') return ch - '0';
    if (ch >= 'a' && ch <= 'f') return ch - 'a' + 10;
    if (ch >= 'A' && ch <= 'F') return ch - 'A' + 10;
    return -1;
}

static void print_hex(const uint8_t *data, size_t len) {
    static const char digits[] = "0123456789abcdef";
    if (len == 0) {
        putchar('-');
        return;
    }
    for (size_t i = 0; i < len; i++) {
        putchar(digits[data[i] >> 4]);
        putchar(digits[data[i] & 0x0fu]);
    }
}

static void handle_status(struct client *c) {
    wl_roundtrip(c);
    printf("STATUS focused=%d offer=%u has_source=%d cancelled=%u sends=%u mimes=",
           c->focused ? 1 : 0, c->current_offer, c->active_source_id != 0 ? 1 : 0,
           c->cancelled_count, c->send_count);
    struct offer *o = c->current_offer ? find_offer(c, c->current_offer) : NULL;
    if (!o || o->mime_count == 0) {
        putchar('-');
    } else {
        for (size_t i = 0; i < o->mime_count; i++) {
            if (i > 0) {
                putchar(',');
            }
            fputs(o->mimes[i], stdout);
        }
    }
    putchar('\n');
    fflush(stdout);
}

static void handle_read(struct client *c, const char *mime) {
    wl_roundtrip(c);
    if (c->current_offer == 0) {
        puts("NO_OFFER");
        fflush(stdout);
        return;
    }
    int pfd[2];
    if (pipe(pfd) < 0) {
        die_errno("pipe");
    }
    set_cloexec(pfd[0]);
    set_cloexec(pfd[1]);
    set_nonblock(pfd[0]);

    struct wire_buf wb;
    wb_init(&wb, c->current_offer, 1); /* wl_data_offer.receive */
    wb_str(&wb, mime);
    wb_send(c, &wb, &pfd[1], 1);
    close(pfd[1]);

    uint8_t *buf = malloc(4096);
    if (!buf) {
        close(pfd[0]);
        die("out of memory");
    }
    size_t cap = 4096, len = 0;
    int64_t deadline = monotonic_ms() + IO_TIMEOUT_MS;
    bool timed_out = false;

    for (;;) {
        int64_t rem = deadline - monotonic_ms();
        if (rem <= 0) {
            timed_out = true;
            break;
        }
        struct pollfd fds[2] = {
            { .fd = pfd[0], .events = POLLIN },
            { .fd = c->fd, .events = POLLIN },
        };
        int rc = poll(fds, 2, (int)rem);
        if (rc < 0) {
            if (errno == EINTR) {
                continue;
            }
            free(buf);
            close(pfd[0]);
            die_errno("poll receive");
        }
        if (rc == 0) {
            timed_out = true;
            break;
        }
        if (fds[1].revents & (POLLIN | POLLHUP | POLLERR)) {
            if (!wl_recv_once(c)) {
                free(buf);
                close(pfd[0]);
                die("Wayland disconnected during clipboard receive");
            }
            wl_dispatch(c);
        }
        if (fds[0].revents & (POLLIN | POLLHUP | POLLERR)) {
            bool done = false;
            for (;;) {
                if (len + 4096 > cap) {
                    if (cap >= MAX_PAYLOAD) {
                        free(buf);
                        close(pfd[0]);
                        die("clipboard payload exceeded limit");
                    }
                    size_t next = cap * 2;
                    if (next > MAX_PAYLOAD) {
                        next = MAX_PAYLOAD;
                    }
                    uint8_t *grown = realloc(buf, next);
                    if (!grown) {
                        free(buf);
                        close(pfd[0]);
                        die("out of memory");
                    }
                    buf = grown;
                    cap = next;
                }
                ssize_t n = read(pfd[0], buf + len, cap - len);
                if (n > 0) {
                    len += (size_t)n;
                } else if (n == 0) {
                    done = true;
                    break;
                } else if (errno == EINTR) {
                    continue;
                } else if (errno == EAGAIN || errno == EWOULDBLOCK) {
                    break;
                } else {
                    done = true;
                    break;
                }
            }
            if (done) {
                break;
            }
        }
    }
    close(pfd[0]);
    if (timed_out) {
        puts("TIMEOUT");
    } else {
        fputs("DATA ", stdout);
        print_hex(buf, len);
        putchar('\n');
    }
    free(buf);
    fflush(stdout);
}

static void handle_claim(struct client *c, const char *hex) {
    wl_roundtrip(c);
    size_t out_len = 0;
    uint8_t *payload = NULL;
    if (strcmp(hex, "-") != 0) {
        size_t hlen = strlen(hex);
        if (hlen % 2 != 0) {
            puts("ERROR invalid hex");
            fflush(stdout);
            return;
        }
        out_len = hlen / 2;
        payload = malloc(out_len > 0 ? out_len : 1);
        if (!payload) {
            die("out of memory");
        }
        for (size_t i = 0; i < out_len; i++) {
            int hi = hex_val(hex[i * 2]);
            int lo = hex_val(hex[i * 2 + 1]);
            if (hi < 0 || lo < 0) {
                free(payload);
                puts("ERROR invalid hex");
                fflush(stdout);
                return;
            }
            payload[i] = (uint8_t)((hi << 4) | lo);
        }
    }
    retire_source(c);
    free(c->source_payload);
    c->source_payload = payload;
    c->source_payload_len = out_len;

    uint32_t src_id = alloc_id(c);
    struct wire_buf wb;
    wb_init(&wb, c->ddm_id, 0); /* wl_data_device_manager.create_data_source */
    wb_u32(&wb, src_id);
    wb_send(c, &wb, NULL, 0);

    wb_init(&wb, src_id, 0); /* wl_data_source.offer */
    wb_str(&wb, "text/plain;charset=utf-8");
    wb_send(c, &wb, NULL, 0);

    wb_init(&wb, src_id, 0); /* wl_data_source.offer */
    wb_str(&wb, "text/plain");
    wb_send(c, &wb, NULL, 0);

    c->active_source_id = src_id;

    wb_init(&wb, c->data_device_id, 1); /* wl_data_device.set_selection */
    wb_u32(&wb, src_id);
    wb_u32(&wb, c->last_serial);
    wb_send(c, &wb, NULL, 0);

    wl_roundtrip(c);
    printf("CLAIMED %u\n", src_id);
    fflush(stdout);
}

static void handle_destroy_source(struct client *c) {
    retire_source(c);
    wl_roundtrip(c);
    puts("DESTROYED");
    fflush(stdout);
}

static void handle_clear(struct client *c) {
    struct wire_buf wb;
    wb_init(&wb, c->data_device_id, 1); /* wl_data_device.set_selection */
    wb_u32(&wb, 0);
    wb_u32(&wb, c->last_serial);
    wb_send(c, &wb, NULL, 0);
    wl_roundtrip(c);
    puts("CLEARED");
    fflush(stdout);
}

static void shutdown_client(struct client *c) {
    struct wire_buf wb;
    if (c->active_source_id != 0) {
        wb_init(&wb, c->active_source_id, 1);
        wb_send(c, &wb, NULL, 0);
        c->active_source_id = 0;
    }
    for (size_t i = 0; i < c->offer_count; i++) {
        send_offer_destroy(c, c->offers[i].id);
    }
    c->offer_count = 0;
    c->current_offer = 0;
    if (c->data_device_id != 0 && c->ddm_ver >= 2) {
        wb_init(&wb, c->data_device_id, 2); /* wl_data_device.release */
        wb_send(c, &wb, NULL, 0);
    }
    if (c->keyboard_id != 0) {
        wb_init(&wb, c->keyboard_id, 0); /* wl_keyboard.release */
        wb_send(c, &wb, NULL, 0);
    }
    if (c->xdg_toplevel_id != 0) {
        wb_init(&wb, c->xdg_toplevel_id, 0); /* xdg_toplevel.destroy */
        wb_send(c, &wb, NULL, 0);
    }
    if (c->xdg_surface_id != 0) {
        wb_init(&wb, c->xdg_surface_id, 0); /* xdg_surface.destroy */
        wb_send(c, &wb, NULL, 0);
    }
    if (c->surface_id != 0) {
        wb_init(&wb, c->surface_id, 0); /* wl_surface.destroy */
        wb_send(c, &wb, NULL, 0);
    }
    if (c->buffer_id != 0) {
        wb_init(&wb, c->buffer_id, 0); /* wl_buffer.destroy */
        wb_send(c, &wb, NULL, 0);
    }
    for (size_t i = 0; i < c->rx_fd_count; i++) {
        close(c->rx_fds[i]);
    }
    c->rx_fd_count = 0;
    if (c->held_fd >= 0) close(c->held_fd);
    free(c->source_payload);
    c->source_payload = NULL;
    close(c->fd);
}

static int connect_wayland(void) {
    const char *display = getenv("WAYLAND_DISPLAY");
    if (!display || !display[0]) {
        die("WAYLAND_DISPLAY is not set");
    }
    struct sockaddr_un addr;
    memset(&addr, 0, sizeof(addr));
    addr.sun_family = AF_UNIX;
    int n = 0;
    if (display[0] == '/') {
        n = snprintf(addr.sun_path, sizeof(addr.sun_path), "%s", display);
    } else {
        const char *runtime = getenv("XDG_RUNTIME_DIR");
        if (!runtime || !runtime[0]) {
            die("XDG_RUNTIME_DIR is not set");
        }
        n = snprintf(addr.sun_path, sizeof(addr.sun_path), "%s/%s", runtime, display);
    }
    if (n <= 0 || (size_t)n >= sizeof(addr.sun_path)) {
        die("Wayland socket path too long");
    }
    int fd = socket(AF_UNIX, SOCK_STREAM, 0);
    if (fd < 0) {
        die_errno("socket");
    }
    set_cloexec(fd);
    if (connect(fd, (struct sockaddr *)&addr, sizeof(addr)) < 0) {
        close(fd);
        die_errno("connect");
    }
    set_nonblock(fd);
    return fd;
}

static bool handle_command_line(struct client *c, char *line) {
    size_t len = strlen(line);
    while (len > 0 && (line[len - 1] == '\n' || line[len - 1] == '\r')) {
        line[--len] = '\0';
    }
    if (len == 0) {
        return true;
    }
    if (strcmp(line, "STATUS") == 0) {
        handle_status(c);
    } else if (strncmp(line, "READ ", 5) == 0) {
        handle_read(c, line + 5);
    } else if (strncmp(line, "CLAIM ", 6) == 0) {
        handle_claim(c, line + 6);
    } else if (strcmp(line, "RETIRE_NEXT") == 0 && !c->hold_next && c->active_source_id) {
        c->retire_next = true;
        puts("RETIRING");
        fflush(stdout);
    } else if (strcmp(line, "HOLD_NEXT") == 0 && c->held_fd < 0 && !c->retire_next) {
        c->hold_next = true;
        puts("HOLDING");
        fflush(stdout);
    } else if (strcmp(line, "HELD") == 0) {
        struct pollfd check = { .fd = c->held_fd, .events = 0 };
        if (c->held_fd < 0) puts("IDLE");
        else if (poll(&check, 1, 0) > 0 && (check.revents & (POLLERR | POLLHUP))) puts("CLOSED");
        else puts("OPEN");
        fflush(stdout);
    } else if (strcmp(line, "RELEASE") == 0 && c->held_fd >= 0) {
        close(c->held_fd);
        c->held_fd = -1;
        puts("RELEASED");
        fflush(stdout);
    } else if (strcmp(line, "DESTROY_SOURCE") == 0) {
        handle_destroy_source(c);
    } else if (strcmp(line, "CLEAR") == 0) {
        handle_clear(c);
    } else if (strcmp(line, "QUIT") == 0) {
        puts("BYE");
        fflush(stdout);
        return false;
    } else {
        printf("ERROR unknown command %s\n", line);
        fflush(stdout);
    }
    return true;
}

/* Optional fixture on the private headless seat. Only inject fixed samples.
 * No keyboard grab or surrounding text is needed. */
static void input_step(struct client *c, const char *cmd) {
    struct wire_buf wb;
    if (!c->ime_id) {
        if (!c->ime_name || !c->seat_name) die("missing headless input method manager or seat");
        uint32_t manager = bind_global(c, c->ime_name, "zwp_input_method_manager_v2", 1, 1);
        uint32_t seat = bind_global(c, c->seat_name, "wl_seat", c->seat_ver, 1);
        c->ime_id = alloc_id(c);
        wb_init(&wb, manager, 0); /* get_input_method */
        wb_u32(&wb, seat);
        wb_u32(&wb, c->ime_id);
        wb_send(c, &wb, NULL, 0);
    }
    wl_roundtrip(c);
    if (c->ime_active && strcmp(cmd, "status\n") != 0) {
        if (strcmp(cmd, "clusters\n") == 0) {
            wb_init(&wb, c->ime_id, 0); /* accent, flag, joined profession */
            wb_str(&wb, "ae\u0301🇹🇷👩🏽‍💻Z");
        } else if (strcmp(cmd, "han\n") == 0 || strcmp(cmd, "geul\n") == 0) {
            wb_init(&wb, c->ime_id, 0); /* separate syllable commits */
            wb_str(&wb, cmd[0] == 'h' ? "한" : "글");
        } else if (strcmp(cmd, "setclock\n") == 0) {
            wb_init(&wb, c->ime_id, 0);
            wb_str(&wb, "0625");
        } else if (strcmp(cmd, "commit\n") == 0 || strcmp(cmd, "invalid\n") == 0) {
            wb_init(&wb, c->ime_id, 0); /* commit_string */
            wb_str(&wb, strcmp(cmd, "commit\n") == 0 ? "東京" : "line\nbreak");
        } else {
            wb_init(&wb, c->ime_id, 1); /* set_preedit_string */
            if (strcmp(cmd, "han-draft\n") == 0 || strcmp(cmd, "geul-draft\n") == 0) {
                wb_str(&wb, cmd[0] == 'h' ? "한" : "글");
                wb_u32(&wb, 3); /* caret after one UTF-8 syllable */
                wb_u32(&wb, 3);
            } else if (strcmp(cmd, "clock\n") == 0) {
                wb_str(&wb, "0625");
                wb_u32(&wb, 2);
                wb_u32(&wb, 2);
            } else if (strcmp(cmd, "preview\n") == 0) {
                wb_str(&wb, "Türkçe");
                wb_u32(&wb, 3);
                wb_u32(&wb, 7);
            } else if (strcmp(cmd, "hide\n") == 0) {
                wb_str(&wb, "仮");
                wb_u32(&wb, UINT32_MAX);
                wb_u32(&wb, UINT32_MAX);
            } else if (strcmp(cmd, "clear\n") == 0) {
                wb_str(&wb, "");
                wb_u32(&wb, 0);
                wb_u32(&wb, 0);
            } else {
                die("unknown input method step");
            }
        }
        wb_send(c, &wb, NULL, 0);
        wb_init(&wb, c->ime_id, 3); /* commit */
        wb_u32(&wb, c->ime_serial);
        wb_send(c, &wb, NULL, 0);
        wl_roundtrip(c);
    }
    puts(c->ime_active ? "ACTIVE" : "INACTIVE");
    fflush(stdout);
}

/* The calculator review uses a private headless Sway seat. The virtual
 * pointer keeps wl_pointer advertised even without a physical device. */
static void headless_pointer(struct client *c) {
    const char *backend = getenv("WLR_BACKENDS");
    if (!backend || strcmp(backend, "headless") != 0 || !c->virtual_pointer_name) {
        die("headless seat needs a virtual pointer manager");
    }
    uint32_t manager = bind_global(c, c->virtual_pointer_name, "zwlr_virtual_pointer_manager_v1",
                                   c->virtual_pointer_ver, 1);
    uint32_t pointer = alloc_id(c);
    struct wire_buf wb;
    wb_init(&wb, manager, 0); /* create_virtual_pointer */
    wb_u32(&wb, 0); /* compositor chooses the seat */
    wb_u32(&wb, pointer);
    wb_send(c, &wb, NULL, 0);
    wl_roundtrip(c);
    puts("READY");
    fflush(stdout);
    char cmd[16];
    while (fgets(cmd, sizeof(cmd), stdin)) {
        if (strncmp(cmd, "ime ", 4) == 0) {
            input_step(c, cmd + 4);
            continue;
        }
        bool select_text = strcmp(cmd, "select\n") == 0;
        bool resize = strcmp(cmd, "resize\n") == 0;
        int dx = select_text ? -137 : (resize ? 28 : 197);
        int dy = select_text ? 0 : (resize ? 18 : 25);
        bool move = strncmp(cmd, "move ", 5) == 0;
        if (move) {
            char end;
            if (sscanf(cmd, "move %4d %4d%c", &dx, &dy, &end) != 3 || end != '\n' ||
                dx < -999 || dx > 999 || dy < -999 || dy > 999)
                die("invalid relative motion");
        }
        if (strcmp(cmd, "drag\n") == 0 || select_text || resize || move) {
            /* A Sway cursor warp can skip motion during an implicit grab. */
            wb_init(&wb, pointer, 0); /* motion in 24.8 fixed point */
            wb_u32(&wb, (uint32_t)monotonic_ms());
            wb_u32(&wb, (uint32_t)(dx * 256));
            wb_u32(&wb, (uint32_t)(dy * 256));
            wb_send(c, &wb, NULL, 0);
            wb_init(&wb, pointer, 4); /* frame */
            wb_send(c, &wb, NULL, 0);
            wl_roundtrip(c);
            if (select_text || resize || move) {
                puts("MOVED");
                fflush(stdout);
            }
            continue;
        }
        bool wheel = strcmp(cmd, "up\n") == 0 || strcmp(cmd, "down\n") == 0;
        bool nudge = strcmp(cmd, "finger-up\n") == 0 || strcmp(cmd, "finger-down\n") == 0;
        if (!wheel && !nudge && strcmp(cmd, "finger\n") != 0) die("unknown scroll step");
        int step = (strcmp(cmd, "down\n") == 0 || strcmp(cmd, "finger-down\n") == 0) ? 1 : -1;
        int frames = wheel || nudge ? 1 : 4;
        for (int frame = 0; frame < frames; frame++) {
            wb_init(&wb, pointer, 5); /* axis_source */
            wb_u32(&wb, wheel ? 0 : 1);
            wb_send(c, &wb, NULL, 0);
            wb_init(&wb, pointer, wheel ? 7 : 3); /* axis_discrete or axis */
            wb_u32(&wb, (uint32_t)monotonic_ms());
            wb_u32(&wb, 0); /* vertical */
            wb_u32(&wb, (uint32_t)(step * (wheel ? 15 : 24) * 256));
            if (wheel) wb_u32(&wb, (uint32_t)step);
            wb_send(c, &wb, NULL, 0);
            wb_init(&wb, pointer, 4); /* frame */
            wb_send(c, &wb, NULL, 0);
            wl_roundtrip(c);
        }
    }
}

int main(int argc, char **argv) {
    bool pointer_only = argc == 2 && strcmp(argv[1], "--headless-pointer") == 0;
    const char *title = "Clipboard Reader";
    const char *app_id = "finn-clipboard-reader";
    for (int i = 1; !pointer_only && i < argc; i++) {
        if (strcmp(argv[i], "--title") == 0 && i + 1 < argc) {
            title = argv[++i];
        } else if (strcmp(argv[i], "--app-id") == 0 && i + 1 < argc) {
            app_id = argv[++i];
        } else {
            fprintf(stderr, "Usage: %s [--title TITLE] [--app-id ID] | --headless-pointer\n", argv[0]);
            return 2;
        }
    }

    signal(SIGPIPE, SIG_IGN);

    struct client c;
    memset(&c, 0, sizeof(c));
    c.held_fd = -1;
    c.fd = connect_wayland();
    c.next_id = 2;

    c.reg_id = alloc_id(&c);
    struct wire_buf wb;
    wb_init(&wb, WL_DISPLAY_ID, 1); /* wl_display.get_registry */
    wb_u32(&wb, c.reg_id);
    wb_send(&c, &wb, NULL, 0);
    wl_roundtrip(&c);

    if (pointer_only) {
        headless_pointer(&c);
        close(c.fd);
        return 0;
    }

    if (!c.compositor_name || !c.shm_name || !c.xdg_name || !c.seat_name || !c.ddm_name) {
        die("compositor missing required Wayland globals");
    }

    c.compositor_id = bind_global(&c, c.compositor_name, "wl_compositor", c.compositor_ver, 4);
    c.shm_id = bind_global(&c, c.shm_name, "wl_shm", c.shm_ver, 1);
    c.xdg_id = bind_global(&c, c.xdg_name, "xdg_wm_base", c.xdg_ver, 2);
    c.seat_id = bind_global(&c, c.seat_name, "wl_seat", c.seat_ver, 7);
    c.ddm_id = bind_global(&c, c.ddm_name, "wl_data_device_manager", c.ddm_ver, 3);
    wl_roundtrip(&c);

    if (c.keyboard_id == 0) {
        die("compositor seat did not advertise keyboard capability");
    }
    c.data_device_id = alloc_id(&c);
    wb_init(&wb, c.ddm_id, 1); /* wl_data_device_manager.get_data_device */
    wb_u32(&wb, c.data_device_id);
    wb_u32(&wb, c.seat_id);
    wb_send(&c, &wb, NULL, 0);
    wl_roundtrip(&c);

    c.surface_id = alloc_id(&c);
    wb_init(&wb, c.compositor_id, 0); /* wl_compositor.create_surface */
    wb_u32(&wb, c.surface_id);
    wb_send(&c, &wb, NULL, 0);

    c.xdg_surface_id = alloc_id(&c);
    wb_init(&wb, c.xdg_id, 2); /* xdg_wm_base.get_xdg_surface */
    wb_u32(&wb, c.xdg_surface_id);
    wb_u32(&wb, c.surface_id);
    wb_send(&c, &wb, NULL, 0);

    c.xdg_toplevel_id = alloc_id(&c);
    wb_init(&wb, c.xdg_surface_id, 1); /* xdg_surface.get_toplevel */
    wb_u32(&wb, c.xdg_toplevel_id);
    wb_send(&c, &wb, NULL, 0);

    wb_init(&wb, c.xdg_toplevel_id, 2); /* xdg_toplevel.set_title */
    wb_str(&wb, title);
    wb_send(&c, &wb, NULL, 0);

    wb_init(&wb, c.xdg_toplevel_id, 3); /* xdg_toplevel.set_app_id */
    wb_str(&wb, app_id);
    wb_send(&c, &wb, NULL, 0);

    wb_init(&wb, c.surface_id, 6); /* wl_surface.commit */
    wb_send(&c, &wb, NULL, 0);

    int64_t map_deadline = monotonic_ms() + IO_TIMEOUT_MS;
    while (!c.mapped) {
        wl_dispatch(&c);
        if (c.mapped) {
            break;
        }
        int64_t rem = map_deadline - monotonic_ms();
        if (rem <= 0) {
            die("timed out waiting for initial xdg_surface.configure");
        }
        struct pollfd pfd = { .fd = c.fd, .events = POLLIN };
        int rc = poll(&pfd, 1, (int)rem);
        if (rc < 0 && errno != EINTR) {
            die_errno("poll map");
        }
        if (rc > 0 && !wl_recv_once(&c)) {
            die("Wayland disconnected before mapping");
        }
    }
    wl_roundtrip(&c);

    puts("READY");
    fflush(stdout);

    set_nonblock(STDIN_FILENO);
    char inbuf[8192];
    size_t inlen = 0;
    bool running = true;

    while (running && !c.closed) {
        struct pollfd fds[2] = {
            { .fd = c.fd, .events = POLLIN },
            { .fd = STDIN_FILENO, .events = POLLIN },
        };
        int rc = poll(fds, 2, 200);
        if (rc < 0) {
            if (errno == EINTR) {
                continue;
            }
            die_errno("poll main");
        }
        if (fds[0].revents & (POLLIN | POLLHUP | POLLERR)) {
            if (!wl_recv_once(&c)) {
                break;
            }
            wl_dispatch(&c);
        }
        if (fds[1].revents & (POLLIN | POLLHUP | POLLERR)) {
            for (;;) {
                if (inlen >= sizeof(inbuf) - 1) {
                    die("stdin command line too long");
                }
                ssize_t n = read(STDIN_FILENO, inbuf + inlen, sizeof(inbuf) - 1 - inlen);
                if (n > 0) {
                    inlen += (size_t)n;
                    inbuf[inlen] = '\0';
                    char *nl = NULL;
                    while ((nl = strchr(inbuf, '\n')) != NULL) {
                        *nl = '\0';
                        if (!handle_command_line(&c, inbuf)) {
                            running = false;
                            break;
                        }
                        size_t consumed = (size_t)(nl - inbuf) + 1;
                        inlen -= consumed;
                        if (inlen > 0) {
                            memmove(inbuf, nl + 1, inlen);
                        }
                        inbuf[inlen] = '\0';
                    }
                    if (!running) {
                        break;
                    }
                } else if (n == 0) {
                    running = false;
                    break;
                } else if (errno == EINTR) {
                    continue;
                } else if (errno == EAGAIN || errno == EWOULDBLOCK) {
                    break;
                } else {
                    die_errno("read stdin");
                }
            }
        }
    }

    shutdown_client(&c);
    return 0;
}
