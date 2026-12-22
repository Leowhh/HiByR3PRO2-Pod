// Integer XRGB compositor. All arithmetic is unsigned modulo 2^32.
// Horizontal and vertical interpolation must round independently.
#include <stdint.h>

static inline uint32_t mix(uint32_t a, uint32_t b, uint32_t w) {
    const uint32_t rb = a & 0xff00ffu;
    const uint32_t x = ((b & 0xff00ffu) - rb) * w + (rb << 8) + 0x800080u;
    // Subtract the *unrounded* red and blue sums to isolate green.
    // Bits above RGB only affect the high byte, which is discarded.
    const uint32_t y = (b - a) * w + (a << 8) - x + 0x808080u;
    return ((x >> 8) & 0xff00ffu) | ((y >> 8) & 0xff00u);
}

void r3_blend_span(uint32_t *restrict out, const uint32_t *a,
                   const uint32_t *b, unsigned n, uint32_t w) {
    for (; n >= 8; n -= 8, out += 8, a += 8, b += 8) {
        for (unsigned i = 0; i < 8; ++i)
            out[i] = mix(a[i], b[i], w);
    }
    for (unsigned i = 0; i < n; ++i)
        out[i] = mix(a[i], b[i], w);
}

// Only interior taps reach here. The final repeated pixel is handled in
// Rust, so both neighbours are addressable even for a clipped subwindow.
void r3_scale_span(uint32_t *restrict out, const uint32_t *top,
                   const uint32_t *bottom, const uint32_t *taps, unsigned n, uint32_t wy) {
    for (unsigned i = 0; i < n; ++i) {
        uint32_t tap = taps[i], j = tap >> 8, wx = tap & 255u;
        uint32_t a = top[j], b = top[j+1], c = bottom[j], d = bottom[j+1];
        out[i] = ((a ^ b) | (a ^ c) | (c ^ d)) == 0
            ? a : mix(mix(a, b, wx), mix(c, d, wx), wy);
    }
}
