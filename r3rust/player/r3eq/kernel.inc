/* 稳态立体声专用。一次只取 64 个采样帧，临时区固定 512 字节。
 * 每段独立递推，左右声道交错计算。同一采样的浮点运算、段次序、
 * 末端限幅和舍入均与原始路径相同。系数斜坡期间仍逐帧计算。 */
static void R3_STEADY(R3Eq *eq, R3_SAMPLE *pcm, int frames)
{
    enum { TILE = 64 };
    float x[TILE][2];
    while (frames > 0) {
        const int count = frames < TILE ? frames : TILE;
        int i, b;
        for (i = 0; i < count; ++i) {
            float scale=eq->pre_cur;
            if (eq->request!=0) scale*=r3eq_edge(eq,pcm[2*i]*(1.0f/R3_UNIT),pcm[2*i+1]*(1.0f/R3_UNIT));
            x[i][0] = (float)pcm[2*i] * scale;
            x[i][1] = (float)pcm[2*i+1] * scale;
        }
        for (b = 0; b < eq->bands; ++b) {
            const R3EqCoef c = eq->cur[b];
            float l1 = eq->s1[b][0], l2 = eq->s2[b][0];
            float r1 = eq->s1[b][1], r2 = eq->s2[b][1];
            if (c.b0 == 1.0f && c.b1 == 0.0f && c.b2 == 0.0f &&
                l1 == 0.0f && l2 == 0.0f && r1 == 0.0f && r2 == 0.0f) continue;
            if (eq->side[b]) {
                int ch=eq->side[b]-1;
                float u=eq->s1[b][ch], v=eq->s2[b][ch];
                for(i=0;i<count;++i) {
                    float a=x[i][ch], d=c.b1*a-c.a1*u+v;
                    x[i][ch]=c.b0*a+u;
                    v+=c.b2*a-c.a2*u;
                    u+=d;
                }
                eq->s1[b][ch]=u; eq->s2[b][ch]=v;
                continue;
            }
            for (i = 0; i < count; ++i) {
                const float l = x[i][0], r = x[i][1];
                const float yl = c.b0 * l + l1;
                const float yr = c.b0 * r + r1;
                const float dl = c.b1*l - c.a1*l1 + l2;
                const float dr = c.b1*r - c.a1*r1 + r2;
                l2 += c.b2*l - c.a2*l1;
                r2 += c.b2*r - c.a2*r1;
                l1 += dl;
                r1 += dr;
                x[i][0] = yl;
                x[i][1] = yr;
            }
            eq->s1[b][0] = l1;
            eq->s1[b][1] = r1;
            eq->s2[b][0] = l2;
            eq->s2[b][1] = r2;
        }
        for (i = 0; i < count; ++i) {
            int ch;
            for (ch = 0; ch < 2; ++ch) {
                float y = x[i][ch];
                if (y < 1e-15f && y > -1e-15f) y = 0.0f;
                y = r3_soft_clip(y * (1.0f/R3_UNIT)) * R3_UNIT;
                pcm[2*i+ch] = (R3_SAMPLE)(y >= 0.0f ? y + 0.5f : y - 0.5f);
            }
        }
        pcm += 2*count;
        frames -= count;
    }
}

/* 原地处理交织有符号 PCM 样本。 */
void R3_PROCESS(void *p, R3_SAMPLE *pcm, int frames, int channels)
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
        R3_SAMPLE *fr = pcm + n * channels;
        if (channels == 2 && eq->ramp_left == 0) {
            R3_STEADY(eq, fr, frames - n);
            return;
        }

        /* 斜坡按帧推进，逐样本插值，不会有台阶。 */
        if (eq->ramp_left > 0) {
            for (b = 0; b < eq->bands; b++) {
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

        float scale=eq->pre_cur;
        if (eq->request!=0) scale*=r3eq_edge(eq,fr[0]*(1.0f/R3_UNIT),channels==2?fr[1]*(1.0f/R3_UNIT):0);
        for (ch = 0; ch < channels; ch++) {
            float x = (float)fr[ch] * scale;

            for (b = 0; b < eq->bands; b++) {
                if (eq->side[b] && eq->side[b]!=ch+1) continue;
                const R3EqCoef *cf = &eq->cur[b];
                float y = cf->b0 * x + eq->s1[b][ch];

                float u = eq->s1[b][ch];
                eq->s1[b][ch] += cf->b1*x - cf->a1*u + eq->s2[b][ch];
                eq->s2[b][ch] += cf->b2*x - cf->a2*u;
                x = y;
            }

            /* 反规格化数在部分 FPU 上要慢几十倍，直接归零。 */
            if (x < 1e-15f && x > -1e-15f) {
                x = 0.0f;
            }
            x = r3_soft_clip(x * (1.0f/R3_UNIT)) * R3_UNIT;
            fr[ch] = (R3_SAMPLE)(x >= 0.0f ? x + 0.5f : x - 0.5f);
        }
    }
}
