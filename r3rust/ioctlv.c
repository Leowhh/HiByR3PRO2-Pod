#include <linux/fb.h>
#include <linux/input.h>

const unsigned long r3_ioctls[] = {
    FBIOGET_VSCREENINFO,
    FBIOGET_FSCREENINFO,
    FBIOPAN_DISPLAY,
    FBIOBLANK,
};
