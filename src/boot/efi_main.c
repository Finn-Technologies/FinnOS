// finn-boot: macOS Startup Manager-inspired UEFI GOP Graphical Bootloader
// layered directly onto the systemd-boot / UAPI Boot Loader Specification.
//
// Unity-compiled freestanding C for x86_64 and aarch64 UEFI (PE32+ Subsystem 10).
// Preserves:
//   - /loader/loader.conf & /loader/entries/*.conf (BLS Type #1)
//   - systemd-boot boot-counting (+<left>-<done>.conf)
//   - /EFI/Linux/*.efi Unified Kernel Images (BLS Type #2, .osrel + .cmdline)
//   - Automatic Windows & macOS EFI detection + UEFI Firmware Setup
//   - systemd Boot Loader Interface EFI variables (4a67b082-0a4c-41cf-b6c7-440b29bb8c4f)
//   - Linux EFI_LOAD_FILE2_PROTOCOL multi-initrd handoff
//   - Keyboard + UEFI Simple Pointer navigation + Text/Debug Console fallback

#include "uefi_abi.h"
#include "bls_parser.h"
#include "boot_ui.h"

/* Unity-include pure freestanding C modules for single-TU PE32+ linking */
#include "bls_parser.c"
#include "boot_ui.c"

/* Freestanding compiler intrinsics */
void *memset(void *dst, int c, size_t n) {
    uint8_t *p = (uint8_t *)dst;
    for (size_t i = 0; i < n; ++i) p[i] = (uint8_t)c;
    return dst;
}

void *memcpy(void *dst, const void *src, size_t n) {
    uint8_t *d = (uint8_t *)dst;
    const uint8_t *s = (const uint8_t *)src;
    for (size_t i = 0; i < n; ++i) d[i] = s[i];
    return dst;
}

static EFI_SYSTEM_TABLE  *gST = NULL;
static EFI_BOOT_SERVICES *gBS = NULL;
static EFI_RUNTIME_SERVICES *gRT = NULL;

static size_t u16_len(const CHAR16 *s) {
    size_t n = 0;
    while (s && s[n]) ++n;
    return n;
}

static void ascii_to_u16(const char *src, CHAR16 *dst, size_t cap) {
    if (!cap) return;
    size_t i = 0;
    while (src && src[i] && i + 1 < cap) {
        dst[i] = (CHAR16)(unsigned char)src[i];
        ++i;
    }
    dst[i] = 0;
}

static void u16_to_ascii(const CHAR16 *src, char *dst, size_t cap) {
    if (!cap) return;
    size_t i = 0;
    while (src && src[i] && i + 1 < cap) {
        dst[i] = (src[i] < 128) ? (char)src[i] : '?';
        ++i;
    }
    dst[i] = '\0';
}

static void normalize_efi_path(const char *in, CHAR16 *out, size_t cap) {
    if (!cap) return;
    size_t j = 0;
    if (in[0] != '\\' && in[0] != '/') {
        if (j + 1 < cap) out[j++] = (CHAR16)'\\';
    }
    for (size_t i = 0; in[i] && j + 1 < cap; ++i) {
        out[j++] = (in[i] == '/') ? (CHAR16)'\\' : (CHAR16)(unsigned char)in[i];
    }
    out[j] = 0;
}

static void con_puts(const char *s) {
    if (!gST || !gST->ConOut) return;
    CHAR16 buf[256];
    size_t i = 0;
    while (s && s[i]) {
        size_t j = 0;
        while (s[i] && j < 252) {
            if (s[i] == '\n') {
                buf[j++] = (CHAR16)'\r';
                buf[j++] = (CHAR16)'\n';
                ++i;
            } else {
                buf[j++] = (CHAR16)(unsigned char)s[i++];
            }
        }
        buf[j] = 0;
        gST->ConOut->OutputString(gST->ConOut, buf);
    }
}

static void set_loader_var_u16(const CHAR16 *name, const CHAR16 *val, UINT32 attrs) {
    if (!gRT || !gRT->SetVariable) return;
    UINTN sz = (u16_len(val) + 1) * sizeof(CHAR16);
    gRT->SetVariable(name, &gSystemdLoaderGuid, attrs, sz, val);
}

static void set_loader_var_ascii(const CHAR16 *name, const char *val) {
    CHAR16 buf[256];
    ascii_to_u16(val, buf, 256);
    set_loader_var_u16(name, buf, EFI_VARIABLE_BOOTSERVICE_ACCESS | EFI_VARIABLE_RUNTIME_ACCESS);
}

static int get_loader_var_ascii(const CHAR16 *name, char out[FINN_BOOT_MAX_STR], int one_shot) {
    CHAR16 buf[FINN_BOOT_MAX_STR];
    UINTN sz = sizeof(buf);
    UINT32 attrs = 0;
    EFI_STATUS st = gRT->GetVariable(name, &gSystemdLoaderGuid, &attrs, &sz, buf);
    if (EFI_ERROR(st)) return 0;
    /* Do not turn a failed deletion into a permanent override. */
    if (one_shot && EFI_ERROR(gRT->SetVariable(name, &gSystemdLoaderGuid, attrs, 0, NULL))) {
        con_puts("finn-boot: could not clear the one-shot setting\n");
        return 0;
    }
    if (sz < 2 * sizeof(CHAR16) || sz > sizeof(buf) || sz % sizeof(CHAR16)) return 0;
    size_t len = sz / sizeof(CHAR16) - 1;
    if (buf[len]) return 0;
    for (size_t i = 0; i < len; ++i) {
        if (!buf[i] || buf[i] >= 128) return 0;
        out[i] = (char)buf[i];
    }
    out[len] = '\0';
    return 1;
}

static int preferred_entry(const BootEntry *entries, int count, const char *choice, int pattern) {
    int trial = -1;
    for (int i = 0; i < count; ++i) {
        const BootEntry *entry = &entries[i];
        /* An explicit EFI filename can retry a failed entry. A persistent
           slot ID must stop matching when its boot budget runs out. */
        if (!pattern && str_eq_ci(choice, entry->id)) return i;
        if (entry->has_boot_count && !entry->tries_left) continue;
        if (pattern && bls_glob_match(choice, entry->id)) return i;
        if (!entry->has_boot_count || trial >= 0) continue;

        /* bootctl also accepts the stable ID without the +left-done suffix.
           Prefer a literal match if a separate uncounted entry exists. */
        size_t end = str_len(entry->id);
        while (end && entry->id[end - 1] != '+') --end;
        if (!end) continue;
        char id[FINN_BOOT_MAX_STR];
        str_copy(id, sizeof(id), entry->id, end - 1);
        str_copy(id + end - 1, sizeof(id) - (end - 1), ".conf", 5);
        if (pattern ? bls_glob_match(choice, id) : str_eq_ci(choice, id)) trial = i;
    }
    return trial;
}

static int boot_selection(BootLoaderConfig *cfg, const BootEntry *entries, int count) {
    char value[FINN_BOOT_MAX_STR];
    if (get_loader_var_ascii(L"LoaderConfigTimeout", value, 0))
        bls_apply_timeout(cfg, value, 0);
    if (get_loader_var_ascii(L"LoaderConfigTimeoutOneShot", value, 1))
        bls_apply_timeout(cfg, value, 1);

    /* Only loader.conf uses glob patterns. */
    if (get_loader_var_ascii(L"LoaderEntryOneShot", value, 1)) {
        int selected = preferred_entry(entries, count, value, 0);
        if (selected >= 0) return selected;
    }
    if (get_loader_var_ascii(L"LoaderEntryDefault", value, 0)) {
        int selected = preferred_entry(entries, count, value, 0);
        if (selected >= 0) return selected;
    }
    int selected = preferred_entry(entries, count, cfg->default_pattern, 1);
    if (selected >= 0) return selected;
    for (int i = 0; i < count; ++i) {
        if (entries[i].has_boot_count && !entries[i].tries_left) continue;
        if (entries[i].kind != ENTRY_KIND_FIRMWARE_SETUP) return i;
    }
    /* Leave exhausted entries available for an explicit manual retry. */
    cfg->timeout_sec = -1;
    return 0;
}

static int interrupt_hidden_menu(void) {
    if (!gST->ConIn) return 0;
    EFI_INPUT_KEY key;
    for (int i = 0; i < 10; ++i) {
        if (!EFI_ERROR(gST->ConIn->ReadKeyStroke(gST->ConIn, &key))) return 1;
        gBS->Stall(10000);
    }
    return 0;
}

static void firmware_type(UINT32 revision, char out[20]) {
    str_copy(out, 20, "UEFI ", 5);
    char *p = append_decimal(out + 5, revision >> 16);
    *p++ = '.';
    /* UEFI encodes 2.10.1 as (2 << 16) | 101. */
    UINT32 minor = revision & 0xffff;
    p = append_decimal(p, minor / 10);
    if (minor % 10) {
        *p++ = '.';
        p = append_decimal(p, minor % 10);
    }
    *p = 0;
}

static int image_file_path(const EFI_DEVICE_PATH_PROTOCOL *node, CHAR16 *out, size_t cap) {
    size_t pos = 0;
    /* File path nodes can be unaligned and omit separators at either end. */
    for (unsigned n = 0; node && n < 256; ++n) {
        size_t len = node->Length;
        if (len < sizeof(*node)) return 0;
        if (node->Type == 0x7f) {
            if (node->SubType != 0xff || len != sizeof(*node) || !pos) return 0;
            out[pos] = 0;
            return 1;
        }
        if (node->Type == 0x04 && node->SubType == 0x04) {
            size_t bytes = len - sizeof(*node);
            if (bytes < 2 || bytes % 2 || bytes / 2 > cap) return 0;
            const uint8_t *name = (const uint8_t *)(node + 1);
            if (name[bytes - 2] || name[bytes - 1]) return 0;
            for (size_t i = 0; i + 2 < bytes; i += 2) {
                CHAR16 ch = (CHAR16)(name[i] | (name[i + 1] << 8));
                if (!ch) return 0;
                if (!i && pos) {
                    if (out[pos - 1] == '\\' && ch == '\\') continue;
                    if (out[pos - 1] != '\\' && ch != '\\') {
                        if (pos + 1 >= cap) return 0;
                        out[pos++] = '\\';
                    }
                }
                if (pos + 1 >= cap) return 0;
                out[pos++] = ch;
            }
        } else if (pos) {
            return 0;
        }
        node = (const EFI_DEVICE_PATH_PROTOCOL *)((const uint8_t *)node + len);
    }
    return 0;
}

static void format_guid_lower(const uint8_t sig[16], char out[37]) {
    static const char hex[] = "0123456789abcdef";
    static const int order[16] = {3,2,1,0, 5,4, 7,6, 8,9, 10,11,12,13,14,15};
    int pos = 0;
    for (int i = 0; i < 16; ++i) {
        if (i == 4 || i == 6 || i == 8 || i == 10) out[pos++] = '-';
        uint8_t b = sig[order[i]];
        out[pos++] = hex[(b >> 4) & 0xF];
        out[pos++] = hex[b & 0xF];
    }
    out[pos] = '\0';
}

static int extract_esp_partuuid(const EFI_DEVICE_PATH_PROTOCOL *dp, char out[37]) {
    for (unsigned n = 0; dp && dp->Type != 0x7f && n < 256; ++n) {
        if (dp->Type == 0x04 && dp->SubType == 0x01 && dp->Length >= sizeof(HARDDRIVE_DEVICE_PATH)) {
            const HARDDRIVE_DEVICE_PATH *hd = (const HARDDRIVE_DEVICE_PATH *)dp;
            if (hd->SignatureType == 0x02) {
                format_guid_lower(hd->Signature, out);
                return 1;
            }
        }
        if (dp->Length < sizeof(EFI_DEVICE_PATH_PROTOCOL)) break;
        dp = (const EFI_DEVICE_PATH_PROTOCOL *)((const uint8_t *)dp + dp->Length);
    }
    return 0;
}

/* A buffer alone leaves a chain-loaded OS without the filesystem it booted from. */
static EFI_DEVICE_PATH_PROTOCOL *child_device_path(const EFI_DEVICE_PATH_PROTOCOL *device,
                                                    const CHAR16 *file) {
    const EFI_DEVICE_PATH_PROTOCOL *node = device;
    size_t prefix = 0;
    for (unsigned n = 0; node && node->Type != 0x7f; ++n) {
        if (n >= 256 || node->Length < sizeof(*node)) return NULL;
        prefix += node->Length;
        node = (const EFI_DEVICE_PATH_PROTOCOL *)((const uint8_t *)device + prefix);
    }
    if (!node || node->SubType != 0xff || node->Length != sizeof(*node)) return NULL;
    size_t bytes = (u16_len(file) + 1) * sizeof(CHAR16);
    if (bytes > UINT16_MAX - sizeof(*node)) return NULL;

    uint8_t *path = NULL;
    UINTN size = prefix + 2 * sizeof(*node) + bytes;
    if (EFI_ERROR(gBS->AllocatePool(EFI_LOADER_DATA, size, (void **)&path)) || !path) return NULL;
    memcpy(path, device, prefix);
    EFI_DEVICE_PATH_PROTOCOL *part = (EFI_DEVICE_PATH_PROTOCOL *)(path + prefix);
    *part = (EFI_DEVICE_PATH_PROTOCOL){0x04, 0x04, (UINT16)(sizeof(*part) + bytes)};
    memcpy(part + 1, file, bytes);
    memcpy(path + size - sizeof(*node), node, sizeof(*node));
    return (EFI_DEVICE_PATH_PROTOCOL *)path;
}

static int read_file_bounded(EFI_FILE_PROTOCOL *root, const CHAR16 *path, UINTN limit,
                             uint8_t **out_buf, UINTN *out_size) {
    EFI_FILE_PROTOCOL *f = NULL;
    if (EFI_ERROR(root->Open(root, &f, path, EFI_FILE_MODE_READ, 0)) || !f) return 0;

    uint8_t info_buf[512];
    UINTN info_sz = sizeof(info_buf);
    if (EFI_ERROR(f->GetInfo(f, &gEfiFileInfoGuid, &info_sz, info_buf))) {
        f->Close(f);
        return 0;
    }
    UINTN fsz = (UINTN)((const EFI_FILE_INFO *)info_buf)->FileSize;
    if (fsz == 0 || fsz > limit) {
        f->Close(f);
        return 0;
    }
    void *buf = NULL;
    if (EFI_ERROR(gBS->AllocatePool(EFI_LOADER_DATA, fsz + 1, &buf)) || !buf) {
        f->Close(f);
        return 0;
    }
    // Some firmware filesystems satisfy large reads in smaller pieces.
    UINTN offset = 0;
    while (offset < fsz) {
        UINTN rd = fsz - offset;
        if (rd > 8U * 1024U * 1024U) rd = 8U * 1024U * 1024U;
        EFI_STATUS st = f->Read(f, &rd, (uint8_t *)buf + offset);
        if (EFI_ERROR(st) || rd == 0 || rd > fsz - offset) {
            f->Close(f);
            gBS->FreePool(buf);
            return 0;
        }
        offset += rd;
    }
    f->Close(f);
    ((uint8_t *)buf)[fsz] = 0;
    *out_buf = (uint8_t *)buf;
    *out_size = fsz;
    return 1;
}

static int read_entire_file(EFI_FILE_PROTOCOL *root, const CHAR16 *path,
                            uint8_t **out_buf, UINTN *out_size) {
    return read_file_bounded(root, path, 128U * 1024U * 1024U, out_buf, out_size);
}

static int file_exists(EFI_FILE_PROTOCOL *root, const CHAR16 *path) {
    EFI_FILE_PROTOCOL *f = NULL;
    if (EFI_ERROR(root->Open(root, &f, path, EFI_FILE_MODE_READ, 0)) || !f) return 0;
    f->Close(f);
    return 1;
}

static void add_auto_efi_entry(EFI_FILE_PROTOCOL *root, BootEntry *entries, int *count,
                               const char *id, const char *title, const char *efi_path,
                               BootOsIcon icon) {
    if (*count >= FINN_BOOT_MAX_ENTRIES) return;
    CHAR16 wpath[FINN_BOOT_MAX_STR];
    normalize_efi_path(efi_path, wpath, FINN_BOOT_MAX_STR);
    if (!file_exists(root, wpath)) return;

    BootEntry *e = &entries[*count];
    memset(e, 0, sizeof(*e));
    str_copy(e->id, sizeof(e->id), id, str_len(id));
    str_copy(e->title, sizeof(e->title), title, str_len(title));
    str_copy(e->efi_path, sizeof(e->efi_path), efi_path, str_len(efi_path));
    e->kind = ENTRY_KIND_EFI_CHAINLOAD;
    e->icon = icon;
    (*count)++;
}

static void scan_bls_entries(EFI_FILE_PROTOCOL *root, BootEntry *entries, int *count) {
    CHAR16 dir_path[64];
    ascii_to_u16("\\loader\\entries", dir_path, 64);
    EFI_FILE_PROTOCOL *dir = NULL;
    if (EFI_ERROR(root->Open(root, &dir, dir_path, EFI_FILE_MODE_READ, 0)) || !dir) return;

    uint8_t info_buf[512];
    for (;;) {
        if (*count >= FINN_BOOT_MAX_ENTRIES) break;
        UINTN sz = sizeof(info_buf);
        if (EFI_ERROR(dir->Read(dir, &sz, info_buf)) || sz == 0) break;
        const EFI_FILE_INFO *fi = (const EFI_FILE_INFO *)info_buf;
        if (fi->Attribute & EFI_FILE_DIRECTORY) continue;

        char fname[FINN_BOOT_MAX_STR];
        u16_to_ascii(fi->FileName, fname, sizeof(fname));
        size_t flen = str_len(fname);
        if (flen < 6 || !str_eq_ci(fname + flen - 5, ".conf")) continue;

        uint8_t *raw = NULL;
        UINTN raw_sz = 0;
        if (read_entire_file(dir, fi->FileName, &raw, &raw_sz)) {
            BootEntry cand;
            if (bls_parse_entry_conf(fname, (const char *)raw, raw_sz, &cand)) {
                entries[*count] = cand;
                (*count)++;
            }
            gBS->FreePool(raw);
        }
    }
    dir->Close(dir);
}

static void scan_uki_entries(EFI_FILE_PROTOCOL *root, BootEntry *entries, int *count) {
    CHAR16 dir_path[64];
    ascii_to_u16("\\EFI\\Linux", dir_path, 64);
    EFI_FILE_PROTOCOL *dir = NULL;
    if (EFI_ERROR(root->Open(root, &dir, dir_path, EFI_FILE_MODE_READ, 0)) || !dir) return;

    uint8_t info_buf[512];
    for (;;) {
        if (*count >= FINN_BOOT_MAX_ENTRIES) break;
        UINTN sz = sizeof(info_buf);
        if (EFI_ERROR(dir->Read(dir, &sz, info_buf)) || sz == 0) break;
        const EFI_FILE_INFO *fi = (const EFI_FILE_INFO *)info_buf;
        if (fi->Attribute & EFI_FILE_DIRECTORY) continue;

        char fname[FINN_BOOT_MAX_STR];
        u16_to_ascii(fi->FileName, fname, sizeof(fname));
        size_t flen = str_len(fname);
        if (flen < 5 || !str_eq_ci(fname + flen - 4, ".efi")) continue;

        char full_path[FINN_BOOT_MAX_STR];
        str_copy(full_path, sizeof(full_path), "\\EFI\\Linux\\", 11);
        str_copy(full_path + 11, sizeof(full_path) - 11, fname, flen);

        /* Read first 256 KiB header/sections to inspect .osrel and .cmdline */
        EFI_FILE_PROTOCOL *f = NULL;
        if (!EFI_ERROR(dir->Open(dir, &f, fi->FileName, EFI_FILE_MODE_READ, 0)) && f) {
            UINTN cap = 256 * 1024;
            void *buf = NULL;
            if (!EFI_ERROR(gBS->AllocatePool(EFI_LOADER_DATA, cap, &buf)) && buf) {
                UINTN rd = cap;
                if (!EFI_ERROR(f->Read(f, &rd, buf)) && rd > 0x80) {
                    BootEntry cand;
                    if (bls_parse_uki_pe(fname, full_path, (const uint8_t *)buf, rd, &cand)) {
                        entries[*count] = cand;
                        (*count)++;
                    }
                }
                gBS->FreePool(buf);
            }
            f->Close(f);
        }
    }
    dir->Close(dir);
}

/* Linux EFI stub LoadFile2 initrd provider */
typedef struct {
    EFI_LOAD_FILE2_PROTOCOL proto;
    uint8_t *parts[FINN_BOOT_MAX_INITRDS];
    UINTN lengths[FINN_BOOT_MAX_INITRDS];
    UINTN size;
} LinuxInitrdProvider;

/* Universal ARM64 images can exceed 128 MiB. Bound the sum, and copy each
   archive straight into the Linux buffer instead of holding a second copy. */
#define FINN_BOOT_INITRD_LIMIT (512U * 1024U * 1024U)

static void free_initrds(LinuxInitrdProvider *prov) {
    for (int i = 0; i < FINN_BOOT_MAX_INITRDS; ++i) {
        if (prov->parts[i]) gBS->FreePool(prov->parts[i]);
        prov->parts[i] = NULL;
    }
}

static EFI_STATUS EFIAPI initrd_load_file(EFI_LOAD_FILE2_PROTOCOL *This,
                                          EFI_DEVICE_PATH_PROTOCOL *FilePath,
                                          BOOLEAN BootPolicy,
                                          UINTN *BufferSize,
                                          void *Buffer) {
    (void)FilePath;
    if (BootPolicy) return EFI_UNSUPPORTED;
    LinuxInitrdProvider *prov = (LinuxInitrdProvider *)This;
    if (!BufferSize) return EFI_INVALID_PARAMETER;
    if (!Buffer || *BufferSize < prov->size) {
        *BufferSize = prov->size;
        return EFI_BUFFER_TOO_SMALL;
    }
    UINTN offset = 0;
    for (int i = 0; i < FINN_BOOT_MAX_INITRDS && prov->parts[i]; ++i) {
        memcpy((uint8_t *)Buffer + offset, prov->parts[i], prov->lengths[i]);
        offset += prov->lengths[i];
    }
    *BufferSize = prov->size;
    return EFI_SUCCESS;
}

#pragma pack(push, 1)
typedef struct {
    VENDOR_DEVICE_PATH       vendor;
    EFI_DEVICE_PATH_PROTOCOL end;
} InitrdDevicePath;
#pragma pack(pop)

static int record_boot_attempt(EFI_FILE_PROTOCOL *root, BootEntry *entry) {
    if (!entry->has_boot_count || !entry->tries_left) return 1;
    char next[FINN_BOOT_MAX_STR];
    if (!bls_format_decremented_filename(entry->id, next, sizeof(next))) return 0;

    const char prefix[] = "\\loader\\entries\\";
    CHAR16 path[sizeof(prefix) - 1 + FINN_BOOT_MAX_STR];
    ascii_to_u16(prefix, path, sizeof(prefix));
    ascii_to_u16(entry->id, path + sizeof(prefix) - 1, FINN_BOOT_MAX_STR);
    EFI_FILE_PROTOCOL *file = NULL;
    if (EFI_ERROR(root->Open(root, &file, path, EFI_FILE_MODE_READ | EFI_FILE_MODE_WRITE, 0)) ||
        !file) return 0;

    /* FileName has variable length. sizeof(EFI_FILE_INFO) includes tail padding. */
    const size_t offset = offsetof(EFI_FILE_INFO, FileName);
    _Alignas(EFI_FILE_INFO) uint8_t buf[offsetof(EFI_FILE_INFO, FileName) +
                                        FINN_BOOT_MAX_STR * sizeof(CHAR16)];
    UINTN size = sizeof(buf);
    EFI_STATUS status = file->GetInfo(file, &gEfiFileInfoGuid, &size, buf);
    int saved = 0;
    if (!EFI_ERROR(status) && size >= offset && size <= sizeof(buf)) {
        EFI_FILE_INFO *info = (EFI_FILE_INFO *)buf;
        ascii_to_u16(next, (CHAR16 *)(buf + offset), FINN_BOOT_MAX_STR);
        info->Size = offset + (str_len(next) + 1) * sizeof(CHAR16);
        if (!EFI_ERROR(file->SetInfo(file, &gEfiFileInfoGuid, info->Size, info))) {
            str_copy(entry->id, sizeof(entry->id), next, str_len(next));
            --entry->tries_left;
            ++entry->tries_done;
            saved = !EFI_ERROR(file->Flush(file));
        }
    }
    return !EFI_ERROR(file->Close(file)) && saved;
}

typedef struct {
    EFI_HANDLE image;
    EFI_FILE_PROTOCOL *root;
    const EFI_DEVICE_PATH_PROTOCOL *device;
} BootVolume;

static EFI_STATUS start_image(const BootVolume *volume, const CHAR16 *target, void *image,
                              UINTN size, const char *options) {
    EFI_DEVICE_PATH_PROTOCOL *path = child_device_path(volume->device, target);
    if (volume->device && !path) return EFI_LOAD_ERROR;
    EFI_HANDLE child = NULL;
    EFI_STATUS status = gBS->LoadImage(0, volume->image, path, image, size, &child);
    if (path) gBS->FreePool(path);
    if (EFI_ERROR(status) || !child) {
        if (child) gBS->UnloadImage(child);
        return EFI_ERROR(status) ? status : EFI_LOAD_ERROR;
    }

    /* A kernel without its requested root or slot arguments is unsafe to start. */
    CHAR16 *args = NULL;
    if (*options) {
        EFI_LOADED_IMAGE_PROTOCOL *loaded = NULL;
        size_t chars = str_len(options) + 1;
        if (EFI_ERROR(gBS->HandleProtocol(child, &gEfiLoadedImageProtocolGuid, (void **)&loaded)) ||
            !loaded || EFI_ERROR(gBS->AllocatePool(EFI_LOADER_DATA, chars * sizeof(CHAR16),
                                                  (void **)&args)) || !args) {
            gBS->UnloadImage(child);
            return EFI_LOAD_ERROR;
        }
        ascii_to_u16(options, args, chars);
        loaded->LoadOptions = args;
        loaded->LoadOptionsSize = (UINT32)(chars * sizeof(CHAR16));
    }
    status = gBS->StartImage(child, NULL, NULL);
    if (args) gBS->FreePool(args);
    return status;
}

static EFI_STATUS boot_selected_entry(const BootVolume *volume, BootEntry *entry) {
    EFI_FILE_PROTOCOL *esp_root = volume->root;
    /* Publish LoaderEntrySelected before handoff */
    set_loader_var_ascii(L"LoaderEntrySelected", entry->id);

    if (entry->kind == ENTRY_KIND_FIRMWARE_SETUP) {
        UINT64 ind = EFI_OS_INDICATIONS_BOOT_TO_FW_UI;
        gRT->SetVariable(L"OsIndications", &gEfiGlobalVariableGuid,
                         EFI_VARIABLE_NON_VOLATILE | EFI_VARIABLE_BOOTSERVICE_ACCESS | EFI_VARIABLE_RUNTIME_ACCESS,
                         sizeof(ind), &ind);
        gRT->ResetSystem(EFI_RESET_WARM, EFI_SUCCESS, 0, NULL);
        return EFI_SUCCESS;
    }

    if (!record_boot_attempt(esp_root, entry)) {
        con_puts("FinnOS could not save the boot attempt. Check the EFI partition.\n");
        return EFI_LOAD_ERROR;
    }

    const char *target_path = (entry->kind == ENTRY_KIND_BLS_LINUX) ? entry->linux_path : entry->efi_path;
    CHAR16 wtarget[FINN_BOOT_MAX_STR];
    normalize_efi_path(target_path, wtarget, FINN_BOOT_MAX_STR);

    uint8_t *img_buf = NULL;
    UINTN img_sz = 0;
    if (!read_entire_file(esp_root, wtarget, &img_buf, &img_sz)) {
        return EFI_NOT_FOUND;
    }

    /* An explicitly requested initrd is required for kernel handoff. */
    EFI_HANDLE initrd_handle = NULL;
    LinuxInitrdProvider initrd_prov = {0};
    InitrdDevicePath initrd_dp;
    if (entry->kind == ENTRY_KIND_BLS_LINUX && entry->initrd_count > 0) {
        for (int i = 0; i < entry->initrd_count; ++i) {
            CHAR16 wrd[FINN_BOOT_MAX_STR];
            normalize_efi_path(entry->initrd_paths[i], wrd, FINN_BOOT_MAX_STR);
            if (!read_file_bounded(esp_root, wrd, FINN_BOOT_INITRD_LIMIT - initrd_prov.size,
                                   &initrd_prov.parts[i], &initrd_prov.lengths[i])) {
                con_puts("FinnOS could not load the required initramfs.\n");
                free_initrds(&initrd_prov);
                gBS->FreePool(img_buf);
                return EFI_LOAD_ERROR;
            }
            initrd_prov.size += initrd_prov.lengths[i];
        }
        initrd_prov.proto.LoadFile = initrd_load_file;
        initrd_dp.vendor.Header.Type = 0x04;     /* MEDIA_DEVICE_PATH */
        initrd_dp.vendor.Header.SubType = 0x03;  /* MEDIA_VENDOR_DP */
        initrd_dp.vendor.Header.Length = (UINT16)sizeof(VENDOR_DEVICE_PATH);
        initrd_dp.vendor.VendorGuid = gLinuxInitrdMediaGuid;
        initrd_dp.end.Type = 0x7F;
        initrd_dp.end.SubType = 0xFF;
        initrd_dp.end.Length = (UINT16)sizeof(EFI_DEVICE_PATH_PROTOCOL);
        EFI_STATUS installed = gBS->InstallMultipleProtocolInterfaces(
            &initrd_handle,
            &gEfiDevicePathProtocolGuid, &initrd_dp,
            &gEfiLoadFile2ProtocolGuid, &initrd_prov,
            NULL);
        if (EFI_ERROR(installed) || !initrd_handle) {
            con_puts("FinnOS could not register the initramfs.\n");
            free_initrds(&initrd_prov);
            gBS->FreePool(img_buf);
            return EFI_LOAD_ERROR;
        }
    }

    EFI_STATUS st = start_image(volume, wtarget, img_buf, img_sz, entry->options);

    if (initrd_handle) {
        gBS->UninstallMultipleProtocolInterfaces(
            initrd_handle,
            &gEfiDevicePathProtocolGuid, &initrd_dp,
            &gEfiLoadFile2ProtocolGuid, &initrd_prov,
            NULL);
    }
    free_initrds(&initrd_prov);
    gBS->FreePool(img_buf);
    return st;
}

static void publish_entries(const BootEntry *entries, int count) {
    static CHAR16 packed[FINN_BOOT_MAX_ENTRIES * FINN_BOOT_MAX_STR];
    size_t pos = 0;
    for (int i = 0; i < count; ++i) {
        for (size_t k = 0; entries[i].id[k]; ++k)
            packed[pos++] = (CHAR16)(unsigned char)entries[i].id[k];
        packed[pos++] = 0;
    }
    gRT->SetVariable(L"LoaderEntries", &gSystemdLoaderGuid,
                     EFI_VARIABLE_BOOTSERVICE_ACCESS | EFI_VARIABLE_RUNTIME_ACCESS,
                     pos * sizeof(CHAR16), packed);
}

static void render_text_fallback(const BootEntry *entries, int count, const BootUiState *ui) {
    if (!gST || !gST->ConOut) return;
    gST->ConOut->ClearScreen(gST->ConOut);
    for (int i = 0; i < count; ++i) {
        con_puts(i == ui->selected_index ? "> " : "  ");
        con_puts(entries[i].title);
        con_puts("\n");
    }
    if (ui->status_banner) {
        con_puts(ui->status_banner);
        con_puts("\n");
    }
}

EFI_STATUS EFIAPI efi_main(EFI_HANDLE ImageHandle, EFI_SYSTEM_TABLE *SystemTable) {
    if (!SystemTable || !SystemTable->BootServices || !SystemTable->RuntimeServices)
        return EFI_INVALID_PARAMETER;
    gST = SystemTable;
    gBS = SystemTable->BootServices;
    gRT = SystemTable->RuntimeServices;

    if (gBS->SetWatchdogTimer) {
        gBS->SetWatchdogTimer(0, 0, 0, NULL);
    }

    /* 1. Locate our own LoadedImage & ESP filesystem */
    EFI_LOADED_IMAGE_PROTOCOL *loaded_img = NULL;
    if (EFI_ERROR(gBS->HandleProtocol(ImageHandle, &gEfiLoadedImageProtocolGuid, (void **)&loaded_img)) || !loaded_img) {
        con_puts("finn-boot: LoadedImage protocol unavailable\n");
        return EFI_LOAD_ERROR;
    }

    EFI_SIMPLE_FILE_SYSTEM_PROTOCOL *sfs = NULL;
    EFI_FILE_PROTOCOL *esp_root = NULL;
    if (EFI_ERROR(gBS->HandleProtocol(loaded_img->DeviceHandle, &gEfiSimpleFileSystemProtocolGuid, (void **)&sfs)) ||
        !sfs || EFI_ERROR(sfs->OpenVolume(sfs, &esp_root)) || !esp_root) {
        con_puts("finn-boot: ESP SimpleFileSystem unavailable\n");
        return EFI_LOAD_ERROR;
    }

    /* 2. Publish systemd Boot Loader Interface metadata EFI variables */
    set_loader_var_ascii(L"LoaderInfo", "finn-boot 1.0");
    if (gST->Hdr.Revision >> 16) {
        char type[20];
        firmware_type(gST->Hdr.Revision, type);
        set_loader_var_ascii(L"LoaderFirmwareType", type);
    }
    if (gST->FirmwareVendor) {
        set_loader_var_u16(L"LoaderFirmwareInfo", gST->FirmwareVendor,
                           EFI_VARIABLE_BOOTSERVICE_ACCESS | EFI_VARIABLE_RUNTIME_ACCESS);
    }
    CHAR16 image_path[512];
    if (image_file_path(loaded_img->FilePath, image_path, 512)) {
        set_loader_var_u16(L"LoaderImageIdentifier", image_path,
                           EFI_VARIABLE_BOOTSERVICE_ACCESS | EFI_VARIABLE_RUNTIME_ACCESS);
    }
    {
        UINT64 features = EFI_LOADER_FEATURE_CONFIG_TIMEOUT |
                          EFI_LOADER_FEATURE_CONFIG_TIMEOUT_ONE_SHOT |
                          EFI_LOADER_FEATURE_ENTRY_DEFAULT |
                          EFI_LOADER_FEATURE_ENTRY_ONESHOT |
                          EFI_LOADER_FEATURE_SORT_KEY;
        gRT->SetVariable(L"LoaderFeatures", &gSystemdLoaderGuid,
                         EFI_VARIABLE_BOOTSERVICE_ACCESS | EFI_VARIABLE_RUNTIME_ACCESS,
                         sizeof(features), &features);
    }
    EFI_DEVICE_PATH_PROTOCOL *device = NULL;
    if (EFI_ERROR(gBS->HandleProtocol(loaded_img->DeviceHandle, &gEfiDevicePathProtocolGuid,
                                      (void **)&device))) device = NULL;
    BootVolume volume = {ImageHandle, esp_root, device};
    {
        char partuuid[37];
        if (extract_esp_partuuid(device, partuuid)) {
            set_loader_var_ascii(L"LoaderDevicePartUUID", partuuid);
        }
    }

    /* 3. Load /loader/loader.conf */
    BootLoaderConfig cfg;
    bls_config_init(&cfg);
    {
        CHAR16 lpath[64];
        ascii_to_u16("\\loader\\loader.conf", lpath, 64);
        uint8_t *raw = NULL;
        UINTN raw_sz = 0;
        if (read_entire_file(esp_root, lpath, &raw, &raw_sz)) {
            bls_parse_loader_conf((const char *)raw, raw_sz, &cfg);
            gBS->FreePool(raw);
        }
    }

    /* 4. Discover BLS Type #1 entries, UKIs, Windows, macOS, and UEFI Firmware Setup */
    static BootEntry entries[FINN_BOOT_MAX_ENTRIES];
    int entry_count = 0;
    scan_bls_entries(esp_root, entries, &entry_count);
    scan_uki_entries(esp_root, entries, &entry_count);
    if (cfg.auto_entries) {
        add_auto_efi_entry(esp_root, entries, &entry_count,
                           "auto-windows", "Windows", "\\EFI\\Microsoft\\Boot\\bootmgfw.efi", OS_ICON_WINDOWS);
        add_auto_efi_entry(esp_root, entries, &entry_count,
                           "auto-macos", "macOS", "\\System\\Library\\CoreServices\\boot.efi", OS_ICON_MACOS);
        add_auto_efi_entry(esp_root, entries, &entry_count,
                           "auto-macos-efi", "macOS", "\\EFI\\Apple\\Boot\\boot.efi", OS_ICON_MACOS);
    }
    if (cfg.auto_firmware && entry_count < FINN_BOOT_MAX_ENTRIES) {
        UINT64 os_ind_sup = 0;
        UINTN ind_sz = sizeof(os_ind_sup);
        if (!EFI_ERROR(gRT->GetVariable(L"OsIndicationsSupported", &gEfiGlobalVariableGuid, NULL, &ind_sz, &os_ind_sup)) &&
            (os_ind_sup & EFI_OS_INDICATIONS_BOOT_TO_FW_UI)) {
            BootEntry *fe = &entries[entry_count++];
            memset(fe, 0, sizeof(*fe));
            str_copy(fe->id, sizeof(fe->id), "auto-reboot-to-firmware-setup", 29);
            str_copy(fe->title, sizeof(fe->title), "Firmware", 8);
            fe->kind = ENTRY_KIND_FIRMWARE_SETUP;
            fe->icon = OS_ICON_FIRMWARE;
        }
    }

    if (entry_count == 0) {
        con_puts("finn-boot: no boot entries found on ESP\n");
        gBS->Stall(3000000);
        return EFI_NOT_FOUND;
    }
    bls_sort_entries(entries, entry_count);

    publish_entries(entries, entry_count);
    int selected = boot_selection(&cfg, entries, entry_count);
    int launch = cfg.timeout_sec == 0 && !interrupt_hidden_menu();

    /* 7. Locate GOP and optional Simple Pointer Protocol */
    EFI_GRAPHICS_OUTPUT_PROTOCOL *gop = NULL;
    if (!cfg.console_text_only) {
        gBS->LocateProtocol(&gEfiGraphicsOutputProtocolGuid, NULL, (void **)&gop);
    }
    EFI_SIMPLE_POINTER_PROTOCOL *pointer = NULL;
    gBS->LocateProtocol(&gEfiSimplePointerProtocolGuid, NULL, (void **)&pointer);

    int text_mode = (!gop || !gop->Blt || !gop->Mode || !gop->Mode->Info);
    int fb_w = text_mode ? 0 : (int)gop->Mode->Info->HorizontalResolution;
    int fb_h = text_mode ? 0 : (int)gop->Mode->Info->VerticalResolution;
    uint32_t *backbuf = NULL;
    if (fb_w <= 0 || fb_h <= 0 || fb_w > INT32_MAX / fb_h) text_mode = 1;
    if (!text_mode) {
        if (EFI_ERROR(gBS->AllocatePool(EFI_LOADER_DATA, (UINTN)fb_w * (UINTN)fb_h * 4U, (void **)&backbuf)) || !backbuf) {
            text_mode = 1;
        }
    }

    BootUiState ui;
    memset(&ui, 0, sizeof(ui));
    ui.selected_index = selected;
    ui.hover_index = -1;
    ui.countdown_total_ms = (cfg.timeout_sec > 0) ? (cfg.timeout_sec * 1000) : 0;
    ui.countdown_ms = ui.countdown_total_ms;
    ui.pointer_x = fb_w / 2;
    ui.pointer_y = fb_h / 2;

    int prev_left_btn = 0;
    int dirty = 1;
    for (;;) {
        if (launch) {
            EFI_STATUS result = boot_selected_entry(&volume, &entries[ui.selected_index]);
            if (!EFI_ERROR(result)) {
                if (backbuf) gBS->FreePool(backbuf);
                return result;
            }
            /* A failed default must leave a way to select Recovery, even with a hidden menu. */
            launch = 0;
            ui.countdown_ms = 0;
            ui.status_banner = result == EFI_NOT_FOUND
                ? "Boot file not found. Choose another entry."
                : "Could not start this entry. Choose another entry.";
            con_puts(ui.status_banner);
            con_puts("\n");
            publish_entries(entries, entry_count);
            dirty = 1;
        }
        if (dirty) {
            if (text_mode) {
                render_text_fallback(entries, entry_count, &ui);
            } else {
                boot_ui_render(backbuf, fb_w, fb_h, entries, entry_count, &ui);
                if (EFI_ERROR(gop->Blt(gop, (EFI_GRAPHICS_OUTPUT_BLT_PIXEL *)backbuf,
                                      EfiBltBufferToVideo, 0, 0, 0, 0, (UINTN)fb_w, (UINTN)fb_h, 0))) {
                    text_mode = 1;
                    continue;
                }
            }
            dirty = 0;
        }

        /* Poll keyboard */
        EFI_INPUT_KEY key;
        if (gST->ConIn && !EFI_ERROR(gST->ConIn->ReadKeyStroke(gST->ConIn, &key))) {
            ui.countdown_ms = 0;
            ui.status_banner = NULL;
            dirty = 1;
            if (key.ScanCode == 0x03 || key.ScanCode == 0x01 || key.UnicodeChar == '\t') {
                /* Right / Up / Tab */
                ui.selected_index = (ui.selected_index + 1) % entry_count;
            } else if (key.ScanCode == 0x04 || key.ScanCode == 0x02) {
                /* Left / Down */
                ui.selected_index = (ui.selected_index + entry_count - 1) % entry_count;
            } else if (key.UnicodeChar == '\r' || key.UnicodeChar == '\n' || key.UnicodeChar == ' ') {
                launch = 1;
                continue;
            } else if (key.UnicodeChar == 't' || key.UnicodeChar == 'T' ||
                       key.UnicodeChar == 'd' || key.UnicodeChar == 'D') {
                if (backbuf) text_mode = !text_mode;
            } else if (key.UnicodeChar == 'r' || key.UnicodeChar == 'R') {
                for (int i = 0; i < entry_count; ++i) {
                    if (entries[i].icon == OS_ICON_RECOVERY) { ui.selected_index = i; break; }
                }
            } else if ((key.UnicodeChar == 'e' || key.UnicodeChar == 'E') && cfg.editor_allowed) {
                const char *options = entries[ui.selected_index].options;
                ui.status_banner = *options ? options : "(no kernel options)";
            } else if (key.UnicodeChar >= '1' && key.UnicodeChar <= '9') {
                int idx = (int)(key.UnicodeChar - '1');
                if (idx < entry_count) ui.selected_index = idx;
            }
        }

        /* Poll UEFI Simple Pointer (mouse/trackpad) */
        if (!text_mode && pointer) {
            EFI_SIMPLE_POINTER_STATE ps;
            if (!EFI_ERROR(pointer->GetState(pointer, &ps))) {
                if (ps.RelativeMovementX != 0 || ps.RelativeMovementY != 0) {
                    ui.pointer_active = 1;
                    ui.countdown_ms = 0;
                    ui.pointer_x += (int)(ps.RelativeMovementX / 16);
                    ui.pointer_y += (int)(ps.RelativeMovementY / 16);
                    if (ui.pointer_x < 0) ui.pointer_x = 0;
                    if (ui.pointer_y < 0) ui.pointer_y = 0;
                    if (ui.pointer_x >= fb_w) ui.pointer_x = fb_w - 1;
                    if (ui.pointer_y >= fb_h) ui.pointer_y = fb_h - 1;
                    int hit_arrow = 0;
                    ui.hover_index = boot_ui_hit_test(fb_w, fb_h, entry_count, ui.selected_index,
                                                      ui.pointer_x, ui.pointer_y, &hit_arrow);
                    dirty = 1;
                }
                if (ps.LeftButton && !prev_left_btn && ui.pointer_active) {
                    int hit_arrow = 0;
                    int hit = boot_ui_hit_test(fb_w, fb_h, entry_count, ui.selected_index,
                                               ui.pointer_x, ui.pointer_y, &hit_arrow);
                    if (hit >= 0) {
                        launch = hit_arrow || hit == ui.selected_index;
                        ui.selected_index = hit;
                        ui.countdown_ms = 0;
                        ui.status_banner = NULL;
                        dirty = 1;
                    }
                }
                prev_left_btn = ps.LeftButton ? 1 : 0;
            }
        }

        /* Step countdown timer */
        gBS->Stall(16000);
        if (ui.countdown_ms > 0) {
            ui.countdown_ms -= 16;
            if (ui.countdown_ms <= 0) launch = 1;
        }
    }
}
