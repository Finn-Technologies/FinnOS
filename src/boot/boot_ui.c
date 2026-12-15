#include "boot_ui.h"

static inline uint32_t bgra_px(uint8_t r, uint8_t g, uint8_t b) {
    return ((uint32_t)b) | ((uint32_t)g << 8) | ((uint32_t)r << 16) | 0xFF000000U;
}

static inline void blend_px(uint32_t *bgra, int w, int h, int x, int y,
                            uint8_t r, uint8_t g, uint8_t b, uint8_t a) {
    if (x < 0 || y < 0 || x >= w || y >= h || a == 0) return;
    if (a == 255) {
        bgra[y * w + x] = bgra_px(r, g, b);
        return;
    }
    uint32_t dst = bgra[y * w + x];
    uint32_t db = dst & 0xFF;
    uint32_t dg = (dst >> 8) & 0xFF;
    uint32_t dr = (dst >> 16) & 0xFF;
    uint32_t ia = 255 - a;
    uint8_t or_ = (uint8_t)((r * a + dr * ia) / 255);
    uint8_t og_ = (uint8_t)((g * a + dg * ia) / 255);
    uint8_t ob_ = (uint8_t)((b * a + db * ia) / 255);
    bgra[y * w + x] = bgra_px(or_, og_, ob_);
}

static void fill_rect(uint32_t *bgra, int w, int h, int rx, int ry, int rw, int rh,
                      uint8_t r, uint8_t g, uint8_t b, uint8_t a) {
    int x0 = rx < 0 ? 0 : rx;
    int y0 = ry < 0 ? 0 : ry;
    int x1 = rx + rw > w ? w : rx + rw;
    int y1 = ry + rh > h ? h : ry + rh;
    for (int y = y0; y < y1; ++y) {
        for (int x = x0; x < x1; ++x) {
            blend_px(bgra, w, h, x, y, r, g, b, a);
        }
    }
}

static void fill_round_rect(uint32_t *bgra, int w, int h,
                            int rx, int ry, int rw, int rh, int rad,
                            uint8_t r, uint8_t g, uint8_t b, uint8_t a) {
    if (rad * 2 > rw) rad = rw / 2;
    if (rad * 2 > rh) rad = rh / 2;
    int r2 = rad * rad;
    for (int y = ry; y < ry + rh; ++y) {
        if (y < 0 || y >= h) continue;
        for (int x = rx; x < rx + rw; ++x) {
            if (x < 0 || x >= w) continue;
            int dx = 0, dy = 0;
            if (x < rx + rad) dx = (rx + rad) - x;
            else if (x >= rx + rw - rad) dx = x - (rx + rw - rad - 1);
            if (y < ry + rad) dy = (ry + rad) - y;
            else if (y >= ry + rh - rad) dy = y - (ry + rh - rad - 1);
            if (dx * dx + dy * dy <= r2) {
                blend_px(bgra, w, h, x, y, r, g, b, a);
            }
        }
    }
}

static void fill_circle(uint32_t *bgra, int w, int h, int cx, int cy, int rad,
                        uint8_t r, uint8_t g, uint8_t b, uint8_t a) {
    int r2 = rad * rad;
    for (int y = cy - rad; y <= cy + rad; ++y) {
        for (int x = cx - rad; x <= cx + rad; ++x) {
            int dx = x - cx, dy = y - cy;
            if (dx * dx + dy * dy <= r2) {
                blend_px(bgra, w, h, x, y, r, g, b, a);
            }
        }
    }
}

static void draw_finn_mark(uint32_t *bgra, int w, int h, int cx, int cy, int dot_r,
                           uint8_t r, uint8_t g, uint8_t b) {
    int off = dot_r * 2 + dot_r / 3;
    /* 2x2 grid of 3 circles + bottom-right 4-point sparkle (NAMING.md visual lockup) */
    fill_circle(bgra, w, h, cx - off / 2, cy - off / 2, dot_r, r, g, b, 255);
    fill_circle(bgra, w, h, cx + off / 2, cy - off / 2, dot_r, r, g, b, 255);
    fill_circle(bgra, w, h, cx - off / 2, cy + off / 2, dot_r, r, g, b, 255);
    /* Diamond sparkle at bottom-right */
    int sx = cx + off / 2, sy = cy + off / 2, sr = dot_r + 2;
    for (int dy = -sr; dy <= sr; ++dy) {
        int span = sr - (dy < 0 ? -dy : dy);
        for (int dx = -span; dx <= span; ++dx) {
            blend_px(bgra, w, h, sx + dx, sy + dy, r, g, b, 255);
        }
    }
}

typedef struct {
    uint16_t offset;
    int8_t x, y;
    uint8_t width, height, advance;
} Glyph;
#include "fixel_medium.h"

static const Glyph *glyph(unsigned char ch) {
    return &glyphs[(ch >= 32 && ch <= 126 ? ch : '?') - 32];
}

static void label(uint32_t *buf, int w, int h, int cx, int baseline,
                  const char *s, int size, int limit) {
    int width = 0, n = 0;
    while (s[n]) {
        int next = width + glyph(s[n])->advance;
        if (next * size > limit * 36) break;
        width = next;
        ++n;
    }
    int dots = s[n] ? 3 : 0;
    int suffix = dots * glyph('.')->advance;
    while (n && (width + suffix) * size > limit * 36)
        width -= glyph(s[--n])->advance;
    int start = cx - (width + suffix) * size / 72;
    int pen = 0;
    for (int i = 0; i < n + dots; ++i) {
        const Glyph *g = glyph(i < n ? s[i] : '.');
        for (int y = 0; y * 36 < g->height * size; ++y) {
            for (int x = 0; x * 36 < g->width * size; ++x) {
                int k = y * 36 / size * g->width + x * 36 / size;
                int a = (coverage[g->offset + k / 2] >> (4 * (k % 2))) & 15;
                blend_px(buf, w, h, start + (pen + g->x) * size / 36 + x,
                         baseline + g->y * size / 36 + y, 248, 248, 250, a * 17);
            }
        }
        pen += g->advance;
    }
}

static int smaller(int a, int b) { return a < b ? a : b; }

void boot_ui_compute_layout(int w, int h, int count, BootCardLayout *cards) {
    if (count < 1 || count > FINN_BOOT_MAX_ENTRIES) return;
    int pitch = smaller(432, smaller(w / 6, h / 4));
    if (pitch < 156) pitch = 156;
    int cols = w / pitch;
    if (cols < 1) cols = 1;
    int rows = (count + cols - 1) / cols;
    pitch = smaller(pitch, smaller(w / cols, h / rows * 4 / 5));
    int row_h = pitch * 5 / 4;
    for (int i = 0; i < count; ++i) {
        int row = i / cols;
        int in_row = smaller(cols, count - row * cols);
        BootCardLayout *c = &cards[i];
        c->w = pitch * 9 / 10;
        c->h = pitch * 9 / 10;
        c->arrow_cx = w / 2 + (2 * (i % cols) + 1 - in_row) * pitch / 2;
        c->x = c->arrow_cx - c->w / 2;
        c->y = (h - rows * row_h) / 2 + row * row_h + pitch / 24;
        c->arrow_r = pitch / 12;
        c->arrow_cy = c->y + pitch;
    }
}

int boot_ui_hit_test(int fb_w, int fb_h, int count, int selected_index,
                     int px, int py, int *hit_boot_arrow) {
    if (hit_boot_arrow) *hit_boot_arrow = 0;
    if (count <= 0 || count > FINN_BOOT_MAX_ENTRIES) return -1;
    BootCardLayout cards[FINN_BOOT_MAX_ENTRIES];
    boot_ui_compute_layout(fb_w, fb_h, count, cards);
    if (selected_index >= 0 && selected_index < count) {
        int dx = px - cards[selected_index].arrow_cx;
        int dy = py - cards[selected_index].arrow_cy;
        int r = cards[selected_index].arrow_r + 4;
        if (dx * dx + dy * dy <= r * r) {
            if (hit_boot_arrow) *hit_boot_arrow = 1;
            return selected_index;
        }
    }
    for (int i = 0; i < count; ++i) {
        if (px >= cards[i].x && px < cards[i].x + cards[i].w &&
            py >= cards[i].y && py < cards[i].y + cards[i].h) {
            return i;
        }
    }
    return -1;
}

static void volume_icon(uint32_t *buf, int w, int h, int cx, int cy, int s, BootOsIcon icon) {
    int x = cx - s / 2, y = cy - s / 2, edge = s / 45 + 1;
    fill_round_rect(buf,w,h,x,y,s,s,s/8, 92,95,101,255);
    fill_round_rect(buf,w,h,x,y,s,s-s/22,s/8, 247,248,251,255);
    int radius = s/9;
    for (int j = 0; j < s-s/10; ++j) {
        int dy = radius - smaller(j, s-s/10-1-j);
        int inset = 0;
        while (dy > 0 && (radius-inset)*(radius-inset) + dy*dy > radius*radius)
            ++inset;
        int v = 238 - 69*j/s;
        fill_rect(buf,w,h,x+edge+inset,y+edge+j,s-2*(edge+inset),1,v,v+2,v+5,255);
    }
    fill_round_rect(buf,w,h,x+s/8,y+s*8/10,s*3/4,s/22,s/44, 49,51,55,255);
    fill_circle(buf,w,h,x+s*4/5,y+s*82/100,edge,122,184,255,255);
    int r = s/5;
    cy -= s/14;
    if (icon == OS_ICON_FINNOS) {
        draw_finn_mark(buf,w,h,cx,cy,r/2,44,48,55);
    } else if (icon == OS_ICON_WINDOWS) {
        for (int i = 0; i < 4; ++i)
            fill_rect(buf,w,h,cx-r+(i%2)*(r+edge),cy-r+(i/2)*(r+edge),
                      r-edge,r-edge,37,105,185,255);
    } else if (icon == OS_ICON_RECOVERY || icon == OS_ICON_FIRMWARE) {
        for (int i = -1; i <= 1; ++i) {
            int yy = cy + i*r*2/3;
            fill_rect(buf,w,h,cx-r,yy-edge,2*r,2*edge,50,53,60,255);
            fill_circle(buf,w,h,cx+(i ? -r/2 : r/2),yy,2*edge,50,53,60,255);
        }
    } else {
        fill_circle(buf,w,h,cx,cy,r,65,68,76,255);
        fill_circle(buf,w,h,cx,cy,r/3,209,211,218,255);
    }
}

void boot_ui_render(uint32_t *bgra, int fb_w, int fb_h, const BootEntry *entries,
                    int count, const BootUiState *state) {
    if (!bgra || fb_w <= 0 || fb_h <= 0) return;
    fill_rect(bgra,fb_w,fb_h,0,0,fb_w,fb_h,0,0,0,255);
    if (!entries || count < 1 || count > FINN_BOOT_MAX_ENTRIES) return;
    BootCardLayout cards[FINN_BOOT_MAX_ENTRIES];
    boot_ui_compute_layout(fb_w,fb_h,count,cards);
    for (int i = 0; i < count; ++i) {
        BootCardLayout c = cards[i];
        int selected = i == (state ? state->selected_index : 0);
        int cx = c.arrow_cx, cy = c.y + c.w*37/100;
        int side = c.w*74/100;
        if (selected || (state && state->hover_index == i)) {
            int v = selected ? 66 : 31;
            fill_round_rect(bgra,fb_w,fb_h,cx-side/2,c.y,side,side,side/5,v,v,v+2,255);
        }
        volume_icon(bgra,fb_w,fb_h,cx,cy,c.w*54/100,entries[i].icon);
        int size = smaller(36,c.w/10);
        if (size < 10) size = 10;
        label(bgra,fb_w,fb_h,cx,c.y+c.h*94/100,entries[i].title,size,c.w);
        if (selected) {
            int r = c.arrow_r, t = r/14 + 1;
            cy = c.arrow_cy;
            fill_circle(bgra,fb_w,fb_h,cx,cy,r,220,220,223,255);
            fill_rect(bgra,fb_w,fb_h,cx-t,cy-r/2,2*t+1,r+t,34,34,36,255);
            for (int j = 0; j <= r/2; ++j)
                for (int d = -1; d <= 1; d += 2)
                    fill_circle(bgra,fb_w,fb_h,cx+d*j,cy-r/2+j,t,34,34,36,255);
        }
    }
    if (state && state->status_banner)
        label(bgra,fb_w,fb_h,fb_w/2,fb_h-18,state->status_banner,18,fb_w-20);
    if (state && state->pointer_active) {
        int px = state->pointer_x;
        int py = state->pointer_y;
        for (int row = 0; row < 16; ++row) {
            int span = (row < 12) ? (row + 1) : (16 - row);
            for (int col = 0; col < span; ++col) {
                int edge = (col == 0 || col == span - 1 || row == 15);
                blend_px(bgra, fb_w, fb_h, px + col, py + row,
                         edge ? 0x0B : 0xFF, edge ? 0x0E : 0xFF, edge ? 0x14 : 0xFF, 255);
            }
        }
    }
}
