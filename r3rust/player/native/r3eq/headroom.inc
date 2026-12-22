/* Design-time magnitude response in the bilinear frequency domain.
 * Evaluate the cascade per channel, including DC, Nyquist and each exact
 * centre. Only configuration changes run this code, never the sample loop.
 * No libm calls across the soft/hard-float boundary. */
typedef struct { float w, a, inv, q2; int shape, side; } Response;

static float peak_at(const Response *f, int count, float w, int channels)
{
    float l = 1, r = 1;
    for (int i = 0; i < count; i++, f++) {
        float u = w / f->w;
        float x = u * u, v;
        if (f->shape == -1) v = (x + f->a) / (x + f->inv);
        else if (f->shape == -2) v = (1 + x*f->a) / (1 + x*f->inv);
        else {
            float p = (1-u)*(1-u), b = u*f->q2;
            v = (p + b*f->a) / (p + b*f->inv);
        }
        if (f->side != 2) l *= v;
        if (f->side != 1) r *= v;
    }
    return channels == 2 && r > l ? r : l;
}

int r3eq_auto_preamp(int bands, const int *hz, const int *gain, const int *shape,
                      int rate, int channels, int attack)
{
    Response f[R3EQ_MAX_BANDS];
    int n = 0;
    for (int i = 0; i < bands && i < R3EQ_MAX_BANDS; i++) {
        if (!gain[i] || hz[i] <= 0 || hz[i] >= rate * 0.45f) continue;
        int tag = shape[i], side = 0, limit = 12000;
        float q = tag > 0 ? tag * 0.1f : 1.15f;
        if (tag >= 10000 && tag < 40000) {
            side = tag/10000 - 1;
            int code = tag % 10000;
            tag = code == 2001 ? -1 : code == 2002 ? -2 : 0;
            q = (code < 10 ? 10 : code > 1600 ? 1600 : code) * 0.01f;
            limit = 24000;
        }
        int g = gain[i] < -limit ? -limit : gain[i] > limit ? limit : gain[i];
        float a = r3_pow10(g / 20000.0f);
        double s = r3_sin(R3_PI * hz[i] / rate);
        f[n++] = (Response){(float)(s*s/(1-s*s)), a, 1/a, 1/(q*q), tag, side};
    }
    float peak = 1;
    if (n) {
        // 48 points per octave in tan(w/2); exact shelf limits at endpoints.
        for (int i = -1; i <= 864 + n; i++) {
            float w = i < 0 ? 0 : i < 864 ? r3_exp2((i-672)/24.0f)
                    : i == 864 ? 1e9f : f[i-865].w;
            float v = peak_at(f, n, w, channels);
            if (v > peak) peak = v;
        }
    }
    int lo = 0, hi = 960;
    while (lo < hi) {
        int mid = (lo+hi)/2;
        if (r3_pow10(mid/100.0f) < peak) lo = mid+1;
        else hi = mid;
    }
    int cut = lo * 100 + (attack > 0 ? attack : 0);
    return cut > 96000 ? -96000 : -cut;
}
