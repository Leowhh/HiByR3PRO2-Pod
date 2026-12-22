/* 图示、参数均衡与听感调校：biquad 级联，硬浮点编译。
 *
 * 整个 Rust 工具链是 soft-float ABI，浮点全走软件模拟，所以 DSP 照
 * minimp3 的做法用 -mhard-float 编进 FPU。正因为两个 ABI 混用，这里的
 * 导出接口只用 void* / int / short，浮点一个都不外露。
 *
 * 同理，本文件不能调用 libm：软浮点的 sqrtf/expf 在硬浮点调用约定下
 * 参数与返回值都是错的。sin/cos/sqrt/10^x 全部自带实现，只依赖
 * 加减乘除，编译器直接落到 FPU 指令上。
 *
 * 结构上参考了 AOSP audio_effects(NBandEQ) 与 CMSIS-DSP 的做法：
 *   - 转置直接 II 型（DF2T）：每段每声道只留两个状态，访存最省；
 *   - 系数与预放大都用斜坡过渡，避免拖滑块松手时的台阶瞬态；
 *   - 独立的预放大（precut/pregain）专治抬升段的削顶。
 */

#include <stdlib.h>

#define R3EQ_MAX_BANDS 46 /* 30 PEQ + 16 voicing */
#define R3EQ_MAX_CH 2

#define R3_PI 3.141592653589793

/* 系数切换的过渡时长（毫秒）。 */
#define R3EQ_RAMP_MS 15

typedef struct {
    float b0, b1, b2, a1, a2;
} R3EqCoef;

typedef struct {
    int bands;
    int channels;
    int rate;
    int started;
    /* 系数：当前值 / 目标值 / 每样本步进。 */
    R3EqCoef cur[R3EQ_MAX_BANDS];
    R3EqCoef tgt[R3EQ_MAX_BANDS];
    R3EqCoef stp[R3EQ_MAX_BANDS];
    /* DF2T 状态。 */
    float s1[R3EQ_MAX_BANDS][R3EQ_MAX_CH];
    float s2[R3EQ_MAX_BANDS][R3EQ_MAX_CH];
    /* 预放大，同样走斜坡。 */
    float pre_cur, pre_tgt, pre_stp, output_gain;
    int ramp_left;
    unsigned char side[R3EQ_MAX_BANDS]; /* 0 both, 1 L, 2 R */
    float fast, slow, attack, request, up, down, smooth, slew;
} R3Eq;

/* ---- 自带初等函数（不碰 libm） ---------------------------------------- */

/* Coefficient design only. Computing cos(w) via sin(pi/2-w) with
 * the former short Taylor series could exceed 1 at 31 Hz / 192 kHz.
 * Use a half-angle identity for cosine, double precision until the
 * small differences have been formed. No libm calls across the ABI. */
static double r3_sin(double x)
{
    if (x > R3_PI * 0.5) x = R3_PI - x;
    double z = x*x;
    double p = 1.0 / 1307674368000.0;
    p = 1.0 / 6227020800.0 - z*p;
    p = 1.0 / 39916800.0 - z*p;
    p = 1.0 / 362880.0 - z*p;
    p = 1.0 / 5040.0 - z*p;
    p = 1.0 / 120.0 - z*p;
    return x * (1.0 - z*(1.0/6.0-z*p));
}

/* 牛顿迭代开方：位运算给初值（约 5% 误差），四次迭代到满精度。 */
static float r3_sqrt(float x)
{
    union { float f; unsigned int i; } u;
    float g;

    if (x <= 0.0f) {
        return 0.0f;
    }
    u.f = x;
    u.i = 0x1fbd1df5u + (u.i >> 1);
    g = u.f;
    g = 0.5f * (g + x / g);
    g = 0.5f * (g + x / g);
    g = 0.5f * (g + x / g);
    g = 0.5f * (g + x / g);
    return g;
}

/* 2^x：拆成整数幂（拼阶码）与 [0,1) 上的五次多项式。 */
static float r3_exp2(float x)
{
    float nf = (float)(int)(x >= 0.0f ? x : x - 0.999999f);
    float f = x - nf;
    float p;
    union { float f; unsigned int i; } u;
    int e;

    p = 1.0f + f * (0.6931472f + f * (0.2402265f + f * (0.0555041f
                + f * (0.0096181f + f * 0.0013334f))));
    e = (int)nf;
    if (e > 127) e = 127;
    if (e < -126) e = -126;
    u.i = (unsigned int)(e + 127) << 23;
    return u.f * p;
}

static float r3_pow10(float x)
{
    return r3_exp2(x * 3.32192809489f);
}

/* ---- 系数设计 --------------------------------------------------------- */

/* kind: 0 = 低架, 1 = 峰值, 2 = 高架（RBJ cookbook，架子 S=1、峰值 Q=1.15）。 */
static void r3eq_band_coef(R3EqCoef *c, int kind, float f0, float gain_db, float rate, int q10)
{
    double a = r3_pow10(gain_db * 0.025f); /* 10^(dB/40) */
    double w0 = 2.0f * R3_PI * f0 / rate;
    double half = r3_sin(w0 * 0.5);
    double cw = 1.0 - 2.0 * half * half;
    double sw = r3_sin(w0);
    double b0, b1, b2, a0, a1, a2;

    if (kind == 0 || kind == 2) {
        /* S=1 时 alpha = sin(w0)/2 * sqrt(2)，两种架子共用。 */
        double alpha = sw * 0.5f * 1.41421356f;
        double tsa = 2.0f * r3_sqrt(a) * alpha;

        if (kind == 0) {
            b0 = a * ((a + 1.0f) - (a - 1.0f) * cw + tsa);
            b1 = 2.0f * a * ((a - 1.0f) - (a + 1.0f) * cw);
            b2 = a * ((a + 1.0f) - (a - 1.0f) * cw - tsa);
            a0 = (a + 1.0f) + (a - 1.0f) * cw + tsa;
            a1 = -2.0f * ((a - 1.0f) + (a + 1.0f) * cw);
            a2 = (a + 1.0f) + (a - 1.0f) * cw - tsa;
        } else {
            b0 = a * ((a + 1.0f) + (a - 1.0f) * cw + tsa);
            b1 = -2.0f * a * ((a - 1.0f) + (a + 1.0f) * cw);
            b2 = a * ((a + 1.0f) + (a - 1.0f) * cw - tsa);
            a0 = (a + 1.0f) - (a - 1.0f) * cw + tsa;
            a1 = 2.0f * ((a - 1.0f) - (a + 1.0f) * cw);
            a2 = (a + 1.0f) - (a - 1.0f) * cw - tsa;
        }
    } else {
        /* 峰值：alpha = sin(w0)/(2Q)，Q = 1.15（比 1 稍窄，抬升更有形）。 */
        double alpha = sw * (q10 >= 10000 ? 50.0f/(float)(q10-10000) : q10 > 0 ? 5.0f / (float)q10 : 0.43478261f);

        b0 = 1.0f + alpha * a;
        b1 = -2.0f * cw;
        b2 = 1.0f - alpha * a;
        a0 = 1.0f + alpha / a;
        a1 = -2.0f * cw;
        a2 = 1.0f - alpha / a;
    }

    /* DF2T in coordinates u=s1, v=s1+s2. Store the deltas directly:
     * 1+a1+a2 can be less than 1e-6. Rounding a1 and a2 separately
     * before summing would move the bass poles. Flat bands have zero
     * input into both states, including on 24-bit material. */
    double direct = b0 / a0;
    double drive = b1 - a1 * direct;
    c->b0 = (float)direct;
    c->b1 = (float)(drive / a0);
    c->b2 = (float)((drive + b2 - a2 * direct) / a0);
    c->a1 = (float)((2*a0 + a1) / a0);
    c->a2 = (float)((a0 + a1 + a2) / a0);
}

/* ---- 导出接口（只用整数与指针） --------------------------------------- */

void *r3eq_new(void)
{
    R3Eq *eq = calloc(1, sizeof(R3Eq));
    if (eq) eq->output_gain = 1.0f;
    return eq;
}

void r3eq_free(void *p)
{
    free(p);
}

void r3eq_reset(void *p)
{
    R3Eq *eq = (R3Eq *)p;
    int b, ch;

    if (eq == NULL) {
        return;
    }
    eq->fast = eq->slow = eq->attack = 0;
    for (b = 0; b < R3EQ_MAX_BANDS; b++) {
        for (ch = 0; ch < R3EQ_MAX_CH; ch++) {
            eq->s1[b][ch] = 0.0f;
            eq->s2[b][ch] = 0.0f;
        }
    }
}

/* Attack envelope, linked across channels. The input level is pre-EQ so
 * moving a parametric peak does not change the detector threshold. */
void r3eq_attack(void *p, int gain_mdb) {
    R3Eq *eq=(R3Eq*)p;
    if (!eq || eq->rate <= 0) return;
    if (gain_mdb < -4350) gain_mdb=-4350;
    if (gain_mdb > 4350) gain_mdb=4350;
    eq->request=(float)gain_mdb/20000.0f;
    if (!gain_mdb) { eq->fast=eq->slow=eq->attack=0; return; }
    eq->up=1/(eq->rate*.0018f);
    eq->down=1/(eq->rate*.021f);
    eq->smooth=1/(eq->rate*.039f);
    eq->slew=1/(eq->rate*.009f);
}
static float r3eq_edge(R3Eq *eq, float l, float r) {
    float al=l<0?-l:l, ar=r<0?-r:r;
    float level=al>ar?al:ar;
    eq->fast+=(level-eq->fast)*(level>eq->fast?eq->up:eq->down);
    eq->slow+=(level-eq->slow)*eq->smooth;
    eq->attack+=(eq->request-eq->attack)*eq->slew;
    // A held bass tone has a crest factor near 1.57 relative to its
    // rectified mean. Leave margin for detector ripple between cycles.
    float amount=(eq->fast-1.70f*eq->slow)/(eq->fast+32.768f);
    if (amount <= 0) return 1;
    return r3_pow10(amount*eq->attack);
}

#include "headroom.inc"

/* 重建系数与预放大。
 *
 * gain_mdb / pre_mdb 都是毫分贝（dB * 1000），避免 Rust 侧引入浮点。
 * 中心频率高过 0.45×采样率的分段失去意义（奈奎斯特附近会畸变），该段
 * 直接置成恒等，但仍占一个槽位——槽位映射必须稳定，斜坡才能逐级插值。
 * 这样 44.1K 以上五段全部有效，只有 22.05K 这类极低采样率才会少段。 */
int r3eq_config(void *p, int bands, const int *hz, const int *gain_mdb,
                int pre_mdb, int rate, int channels, const int *shape)
{
    R3Eq *eq = (R3Eq *)p;
    int n, i, ramp;

    if (eq == NULL || hz == NULL || gain_mdb == NULL) {
        return -1;
    }
    if (rate <= 0 || channels <= 0 || channels > R3EQ_MAX_CH) {
        eq->bands = 0;
        return -1;
    }
    if (bands > R3EQ_MAX_BANDS) {
        bands = R3EQ_MAX_BANDS;
    }
    n = bands < 0 ? 0 : bands;

    eq->channels = channels;
    eq->rate = rate;

    for (i = 0; i < R3EQ_MAX_BANDS; i++) {
        R3EqCoef c;

        c.b0 = 1.0f;
        c.b1 = 0.0f;
        c.b2 = 0.0f;
        c.a1 = 2.0f;
        c.a2 = 1.0f;
        if (i < n) {
            int g = gain_mdb[i];
            float f0 = (float)hz[i];

            /* Legacy shapes are Q x10 or -1/-2. Detailed bands use a
             * decimal channel tag plus Q x100 or 2001/2002 for shelves. */
            int tag = shape[i], side = 0, max_gain=12000;
            if (tag >= 10000 && tag < 40000) {
                side=tag/10000-1;
                int v=tag%10000;
                tag=v==2001 ? -1 : v==2002 ? -2 : 10000+(v<10?10:v>1600?1600:v);
                max_gain=24000;
            }
            if (eq->side[i]!=side) {
                eq->side[i]=side;
                eq->s1[i][0]=eq->s1[i][1]=eq->s2[i][0]=eq->s2[i][1]=0;
            }
            if (g > max_gain) g = max_gain;
            if (g < -max_gain) g = -max_gain;
            if (f0 > 0.0f && f0 < (float)rate * 0.45f) {
                int kind = tag == -1 ? 0 : (tag == -2 ? 2 : 1);
                r3eq_band_coef(&c, kind, f0, (float)g / 1000.0f, (float)rate, tag);
                if (g == 0) {
                    c.b0 = 1.0f;
                    c.b1 = c.b2 = 0.0f;
                }
            }
        }
        eq->tgt[i] = c;
    }
    if (eq->bands != n) {
        r3eq_reset(eq);
        eq->started = 0;
    }
    eq->bands = n;

    if (pre_mdb > 0) {
        pre_mdb = 0;
    }
    if (pre_mdb < -96000) {
        pre_mdb = -96000;
    }
    eq->pre_tgt = r3_pow10((float)pre_mdb / 20000.0f);

    /* 第一次配置直接落位；之后一律斜坡过渡。 */
    ramp = eq->started ? (rate * R3EQ_RAMP_MS / 1000) : 0;
    if (ramp < 32) {
        ramp = eq->started ? 32 : 0;
    }
    eq->started = 1;

    if (ramp <= 0) {
        for (i = 0; i < R3EQ_MAX_BANDS; i++) {
            eq->cur[i] = eq->tgt[i];
        }
        eq->pre_cur = eq->pre_tgt;
        eq->ramp_left = 0;
    } else {
        float inv = 1.0f / (float)ramp;

        for (i = 0; i < R3EQ_MAX_BANDS; i++) {
            eq->stp[i].b0 = (eq->tgt[i].b0 - eq->cur[i].b0) * inv;
            eq->stp[i].b1 = (eq->tgt[i].b1 - eq->cur[i].b1) * inv;
            eq->stp[i].b2 = (eq->tgt[i].b2 - eq->cur[i].b2) * inv;
            eq->stp[i].a1 = (eq->tgt[i].a1 - eq->cur[i].a1) * inv;
            eq->stp[i].a2 = (eq->tgt[i].a2 - eq->cur[i].a2) * inv;
        }
        eq->pre_stp = (eq->pre_tgt - eq->pre_cur) * inv;
        eq->ramp_left = ramp;
    }
    return 0;
}

/* Keep the filter state independent of listening volume. This runs once per
 * block, after configuration. The Rust/C boundary only carries integers.
 * Apply gain after filtering, before the one saturating conversion. */
void r3eq_output_gain(void *p, int volume, int replay_q15)
{
    R3Eq *eq = (R3Eq *)p;
    if (eq) eq->output_gain = (float)(volume * replay_q15) / 3276800.0f;
}

/* Unit gain must preserve both signed endpoints and all 24 significant bits.
 * Do not add 0.5 before testing full scale (positive 16-bit wraparound). */
static inline int r3_quantize(float x, float unit)
{
    float limit = 32768.0f * unit;
    if (x >= limit - 1.0f) return (int)limit - 1;
    if (x <= -limit) return -(int)limit;
    return (int)(x >= 0 ? x + 0.5f : x - 0.5f);
}

#define R3_SAMPLE short
#define R3_UNIT 1.0f
#define R3_STEADY r3eq_stereo_steady
#define R3_PROCESS r3eq_process
#include "kernel.inc"
#undef R3_SAMPLE
#undef R3_UNIT
#undef R3_STEADY
#undef R3_PROCESS

#define R3_SAMPLE int
#define R3_UNIT 256.0f
#define R3_STEADY r3eq_stereo_steady24
#define R3_PROCESS r3eq_process24
#include "kernel.inc"
