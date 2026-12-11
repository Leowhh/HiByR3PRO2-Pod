/* 5 段图形均衡器：biquad 级联，硬浮点编译。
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

#define R3EQ_MAX_BANDS 5
#define R3EQ_MAX_CH 2

#define R3_PI 3.14159265358979f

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
    float pre_cur, pre_tgt, pre_stp;
    int ramp_left;
} R3Eq;

/* ---- 自带初等函数（不碰 libm） ---------------------------------------- */

/* [0, pi/2] 上的正弦，9 阶泰勒，最大误差 < 1e-7。 */
static float r3_sin_q(float x)
{
    float x2 = x * x;
    return x * (1.0f - x2 * (1.0f / 6.0f
                - x2 * (1.0f / 120.0f
                - x2 * (1.0f / 5040.0f - x2 / 362880.0f))));
}

/* 只用于 w0 ∈ (0, pi]，用对称性折到 [0, pi/2]。 */
static float r3_sin(float w)
{
    if (w > R3_PI * 0.5f) {
        w = R3_PI - w;
    }
    return r3_sin_q(w);
}

/* 同上，折到 [0, pi/2] 后取负。注意是 -cos(pi-w)，不是 -sin(pi-w)：
 * 14 kHz 段在 44.1K 下 w0≈1.99 rad，正好走这个分支，写错会让高架段的
 * 系数完全失真（a0 可能接近 0，增益直接炸掉）。 */
static float r3_cos(float w)
{
    if (w <= R3_PI * 0.5f) {
        return r3_sin_q(R3_PI * 0.5f - w);
    }
    return -r3_sin_q(w - R3_PI * 0.5f);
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
static void r3eq_band_coef(R3EqCoef *c, int kind, float f0, float gain_db, float rate)
{
    float a = r3_pow10(gain_db * 0.025f); /* 10^(dB/40) */
    float w0 = 2.0f * R3_PI * f0 / rate;
    float cw = r3_cos(w0);
    float sw = r3_sin(w0);
    float b0, b1, b2, a0, a1, a2;

    if (kind == 0 || kind == 2) {
        /* S=1 时 alpha = sin(w0)/2 * sqrt(2)，两种架子共用。 */
        float alpha = sw * 0.5f * 1.41421356f;
        float tsa = 2.0f * r3_sqrt(a) * alpha;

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
        float alpha = sw * 0.43478261f;

        b0 = 1.0f + alpha * a;
        b1 = -2.0f * cw;
        b2 = 1.0f - alpha * a;
        a0 = 1.0f + alpha / a;
        a1 = -2.0f * cw;
        a2 = 1.0f - alpha / a;
    }

    c->b0 = b0 / a0;
    c->b1 = b1 / a0;
    c->b2 = b2 / a0;
    c->a1 = a1 / a0;
    c->a2 = a2 / a0;
}

/* ---- 导出接口（只用整数与指针） --------------------------------------- */

void *r3eq_new(void)
{
    return calloc(1, sizeof(R3Eq));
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
    for (b = 0; b < R3EQ_MAX_BANDS; b++) {
        for (ch = 0; ch < R3EQ_MAX_CH; ch++) {
            eq->s1[b][ch] = 0.0f;
            eq->s2[b][ch] = 0.0f;
        }
    }
}

/* 重建系数与预放大。
 *
 * gain_mdb / pre_mdb 都是毫分贝（dB * 1000），避免 Rust 侧引入浮点。
 * 中心频率高过 0.45×采样率的分段失去意义（奈奎斯特附近会畸变），该段
 * 直接置成恒等，但仍占一个槽位——槽位映射必须稳定，斜坡才能逐级插值。
 * 这样 44.1K 以上五段全部有效，只有 22.05K 这类极低采样率才会少段。 */
int r3eq_config(void *p, int bands, const int *hz, const int *gain_mdb,
                int pre_mdb, int rate, int channels)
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
        c.a1 = 0.0f;
        c.a2 = 0.0f;
        if (i < n) {
            int g = gain_mdb[i];
            float f0 = (float)hz[i];

            if (g > 12000) g = 12000;
            if (g < -12000) g = -12000;
            if (f0 > 0.0f && f0 < (float)rate * 0.45f) {
                int kind = (i == 0) ? 0 : ((i == n - 1) ? 2 : 1);
                r3eq_band_coef(&c, kind, f0, (float)g / 1000.0f, (float)rate);
            }
        }
        eq->tgt[i] = c;
    }
    eq->bands = R3EQ_MAX_BANDS;

    if (pre_mdb > 0) {
        pre_mdb = 0;
    }
    if (pre_mdb < -24000) {
        pre_mdb = -24000;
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

/* 软限幅兜底。
 *
 * 抬升段叠上去以后峰值很容易越过满量程，而这里又在软件音量之前，所以
 * 一旦按 i16 硬削，折角就永久写进波形了——听感就是"爆电平"。改成在
 * -2.7 dBFS 附近开始渐进压缩：导数在拐点处连续，不产生咔声，抬升带来
 * 的响度也留得住。 */
static float r3_soft_clip(float x)
{
    const float knee = 24000.0f;
    const float room = 32767.0f - knee;
    float a = x < 0.0f ? -x : x;
    float t, y;

    if (a <= knee) {
        return x;
    }
    t = (a - knee) / room;
    y = knee + room * (t / (1.0f + t));
    return x < 0.0f ? -y : y;
}

/* 原地处理交织 16 位 PCM 样本。 */
void r3eq_process(void *p, short *pcm, int frames, int channels)
{
    R3Eq *eq = (R3Eq *)p;
    int n, ch, b;

    if (eq == NULL || pcm == NULL || frames <= 0 || channels <= 0) {
        return;
    }
    if (channels > R3EQ_MAX_CH || eq->channels != channels || eq->bands <= 0) {
        return;
    }

    for (n = 0; n < frames; n++) {
        short *fr = pcm + n * channels;

        /* 斜坡按帧推进，逐样本插值，不会有台阶。 */
        if (eq->ramp_left > 0) {
            for (b = 0; b < R3EQ_MAX_BANDS; b++) {
                eq->cur[b].b0 += eq->stp[b].b0;
                eq->cur[b].b1 += eq->stp[b].b1;
                eq->cur[b].b2 += eq->stp[b].b2;
                eq->cur[b].a1 += eq->stp[b].a1;
                eq->cur[b].a2 += eq->stp[b].a2;
            }
            eq->pre_cur += eq->pre_stp;
            if (--eq->ramp_left == 0) {
                for (b = 0; b < R3EQ_MAX_BANDS; b++) {
                    eq->cur[b] = eq->tgt[b];
                }
                eq->pre_cur = eq->pre_tgt;
            }
        }

        for (ch = 0; ch < channels; ch++) {
            float x = (float)fr[ch] * eq->pre_cur;

            for (b = 0; b < eq->bands; b++) {
                const R3EqCoef *cf = &eq->cur[b];
                float y = cf->b0 * x + eq->s1[b][ch];

                eq->s1[b][ch] = cf->b1 * x - cf->a1 * y + eq->s2[b][ch];
                eq->s2[b][ch] = cf->b2 * x - cf->a2 * y;
                x = y;
            }

            /* 反规格化数在部分 FPU 上要慢几十倍，直接归零。 */
            if (x < 1e-15f && x > -1e-15f) {
                x = 0.0f;
            }
            x = r3_soft_clip(x);
            fr[ch] = (short)(x >= 0.0f ? x + 0.5f : x - 0.5f);
        }
    }
}
