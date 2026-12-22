#ifndef R3_QA_FB_LAYOUT_H
#define R3_QA_FB_LAYOUT_H

#include <linux/fb.h>

/* The RGB666 panel scans two little-endian XRGB8888 pages. */
enum {
    FB_WIDTH = 480,
    FB_HEIGHT = 720,
    FB_STRIDE = FB_WIDTH * 4,
    FB_PAGE_BYTES = FB_HEIGHT * FB_STRIDE,
};

static inline int fb_layout_ok(const struct fb_fix_screeninfo *fix,
                               const struct fb_var_screeninfo *v) {
    return v->xres == FB_WIDTH && v->yres == FB_HEIGHT &&
           v->xres_virtual == FB_WIDTH && v->yres_virtual == 2 * FB_HEIGHT &&
           v->xoffset == 0 && (v->yoffset == 0 || v->yoffset == FB_HEIGHT) &&
           fix->line_length == FB_STRIDE && fix->smem_len >= 2 * FB_PAGE_BYTES &&
           v->bits_per_pixel == 32 && v->transp.length == 0 &&
           v->red.offset == 16 && v->green.offset == 8 && v->blue.offset == 0 &&
           v->red.length == 8 && v->green.length == 8 && v->blue.length == 8 &&
           !(v->red.msb_right | v->green.msb_right | v->blue.msb_right);
}

#endif
