// SPDX-License-Identifier: Apache-2.0
// Adapted from ab_glyph_rasterizer 0.1.10 (Alex Butler; see
// ../LICENSE-ab_glyph_rasterizer). C implementation for the X1600 FPU.
// Preserve the original edge areas, tessellation thresholds and operation
// order. Rounding differently here creates fringes when a glyph is redrawn.
#include <stdint.h>
#include <float.h>

typedef struct { float x, y; } Point;
typedef struct { uint32_t n; Point p[4]; } Segment;
typedef struct { uint32_t w, h; float *area; } Raster;

static inline Point mix(Point a, Point b, float t) {
    return (Point){a.x + t * (b.x - a.x), a.y + t * (b.y - a.y)};
}

static inline float distance(Point a, Point b) {
    float dx = b.x - a.x, dy = b.y - a.y;
    return __builtin_sqrtf(dx * dx + dy * dy);
}

static void line(Raster r, Point a, Point b) {
    if (__builtin_fabsf(a.y - b.y) <= FLT_EPSILON) return;
    float sign = 1;
    if (a.y > b.y) { Point tmp = b; b = a; a = tmp; sign = -1; }
    float slope = (b.x - a.x) / (b.y - a.y);
    float x = a.x;
    if (a.y < 0) x -= a.y * slope;
    for (int y = a.y < 0 ? 0 : (int)a.y; y < (int)r.h && y < b.y; ++y) {
        float height = (b.y < y+1 ? b.y : y+1) - (a.y > y ? a.y : y);
        float next = x + slope * height;
        float d = sign * height;
        float l = x < next ? x : next, h = x < next ? next : x;
        // Bounds also guard the conversions in the presence of bad font data.
        if (!(l >= -4096 && h <= 4096)) return;
        int left = (int)l - (l < (int)l), right = (int)h + (h > (int)h);
        int start = y * (int)r.w + left;
        int count = right - left;
        if (start < 0 || start + (count > 1 ? count : 1) >= (int)(r.w * r.h + 4)) continue;
        float *edge = r.area + start;
        if (count <= 1) {
            float fraction = 0.5f * (x + next) - left;
            edge[0] += d - d * fraction;
            edge[1] += d * fraction;
        } else {
            float inv = 1.f / (h - l);
            float u = l - left, v = h - right + 1.f;
            float first = 0.5f * inv * (1.f - u) * (1.f - u);
            float last = 0.5f * inv * v * v;
            edge[0] += d * first;
            if (count == 2) {
                edge[1] += d * (1.f - first - last);
            } else {
                float a1 = inv * (1.5f - u);
                edge[1] += d * (a1 - first);
                for (int k = 2; k < count - 1; ++k) edge[k] += d * inv;
                float a2 = a1 + (count - 3) * inv;
                edge[count-1] += d * (1.f - a2 - last);
            }
            edge[count] += d * last;
        }
        x = next;
    }
}

static void quad(Raster r, Point a, Point b, Point c) {
    float dx = a.x - 2.f*b.x + c.x, dy = a.y - 2.f*b.y + c.y;
    float dev = dx*dx + dy*dy;
    if (dev >= 0.333f) {
        int n = 1 + (int)__builtin_sqrtf(__builtin_sqrtf(3.f * dev));
        float step = 1.f / n, t = 0;
        Point prev = a;
        for (int i = 1; i < n; ++i) {
            t += step;
            Point p = mix(mix(a,b,t), mix(b,c,t), t);
            line(r, prev, p);
            prev = p;
        }
        a = prev;
    }
    line(r, a, c);
}

static void cubic(Raster r, Point a, Point b, Point c, Point d, int depth) {
    float path = distance(a,b) + distance(b,c) + distance(c,d);
    float chord = distance(a,d);
    if (depth < 16 && path*path - chord*chord > 0.35f*0.35f) {
        Point ab = mix(a,b,.5f), bc = mix(b,c,.5f), cd = mix(c,d,.5f);
        Point abc = mix(ab,bc,.5f), bcd = mix(bc,cd,.5f);
        Point mid = mix(abc,bcd,.5f);
        cubic(r,a,ab,abc,mid,depth+1);
        cubic(r,mid,bcd,cd,d,depth+1);
    } else {
        line(r,a,d);
    }
}

// The caller owns a zeroed w*h+4 float scratch buffer and w*h mask bytes.
// Even the scale factors cross the ABI boundary by address.
int r3_glyph(const Segment *s, uint32_t count, const float transform[4],
             uint32_t w, uint32_t h, float *area, uint8_t *mask) {
    if (!w || !h || w >= 512 || h >= 512) return 0;
    Raster r = {w,h,area};
    for (uint32_t k = 0; k < count; ++k, ++s) {
        Point p[4];
        if (s->n < 2 || s->n > 4) return 0;
        for (uint32_t i = 0; i < s->n; ++i) {
            float x = s->p[i].x * transform[0] + transform[2];
            float y = s->p[i].y * transform[1] + transform[3];
            if (!(__builtin_fabsf(x) <= 4096 && __builtin_fabsf(y) <= 4096)) return 0;
            p[i] = (Point){x,y};
        }
        if (s->n == 2) line(r,p[0],p[1]);
        else if (s->n == 3) quad(r,p[0],p[1],p[2]);
        else cubic(r,p[0],p[1],p[2],p[3],0);
    }
    float sum = 0;
    for (uint32_t i = 0; i < w*h; ++i) {
        sum += area[i];
        float value = __builtin_fabsf(sum) * 255.f;
        if (!(value < 255.f)) mask[i] = 255;
        else {
            int whole = (int)value;
            mask[i] = (uint8_t)(whole + (value - whole >= .5f));
        }
    }
    return 1;
}
