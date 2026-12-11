// LD_PRELOAD tracer for the stock hiby_player (glibc, hard-float MIPS).
// Wraps open/openat/ioctl (raw) plus the libasound entry points the player
// uses, logging arguments and return values to /usr/data/r3dev/preload.log.
// Built -nostdlib; everything goes through glibc syscall()/dlsym().
#include <stdarg.h>

#define O_WRONLY 1
#define O_CREAT 0x100
#define O_APPEND 0x800

#define NR_WRITE 4004
#define NR_OPEN 4005
#define NR_IOCTL 4054
#define NR_OPENAT 4288

#define RTLD_NEXT ((void *)-1L)

extern long syscall(long number, ...);
extern void *dlsym(void *handle, const char *symbol);

static int log_fd = -1;

static long slen(const char *s) {
    long n = 0;
    while (s && s[n]) n++;
    return n;
}

static void log_write(const char *s, long n) {
    if (log_fd >= 0 && n > 0) syscall(NR_WRITE, log_fd, (long)s, n);
}

static char *put_str(char *p, const char *s) {
    long n = slen(s);
    if (n > 200) n = 200;
    for (long i = 0; i < n; i++) *p++ = s[i];
    return p;
}

static char *put_hex(char *p, unsigned long v) {
    static const char hx[] = "0123456789abcdef";
    char tmp[16];
    int i = 0;
    *p++ = '0';
    *p++ = 'x';
    if (v == 0) tmp[i++] = '0';
    while (v) {
        tmp[i++] = hx[v & 15];
        v >>= 4;
    }
    while (i) *p++ = tmp[--i];
    return p;
}

static char *put_dec(char *p, long v) {
    char tmp[24];
    int i = 0;
    if (v < 0) {
        *p++ = '-';
        v = -v;
    }
    if (v == 0) tmp[i++] = '0';
    while (v) {
        tmp[i++] = '0' + (v % 10);
        v /= 10;
    }
    while (i) *p++ = tmp[--i];
    return p;
}

static void log_line(char *buf, char *p) {
    *p++ = '\n';
    log_write(buf, p - buf);
}

// name=value\n style helper used by the ALSA wrappers.
static void alog2(const char *name, long v) {
    char buf[256];
    char *p = put_str(buf, name);
    *p++ = '=';
    p = put_dec(p, v);
    log_line(buf, p);
}

static void alog_str(const char *name, const char *s) {
    char buf[512];
    char *p = put_str(buf, name);
    *p++ = '=';
    p = put_str(p, s);
    log_line(buf, p);
}

static void alog_hex(const char *name, unsigned long v) {
    char buf[256];
    char *p = put_str(buf, name);
    *p++ = '=';
    p = put_hex(p, v);
    log_line(buf, p);
}

static void alog_pair(const char *name, long a, long b) {
    char buf[256];
    char *p = put_str(buf, name);
    *p++ = '=';
    p = put_dec(p, a);
    *p++ = ',';
    p = put_dec(p, b);
    log_line(buf, p);
}

static void alog_pair3(const char *name, long a, long b, long c) {
    char buf[256];
    char *p = put_str(buf, name);
    *p++ = '=';
    p = put_dec(p, a);
    *p++ = ',';
    p = put_dec(p, b);
    *p++ = ',';
    p = put_dec(p, c);
    log_line(buf, p);
}

static void open_log(void) {
    if (log_fd < 0) {
        log_fd = (int)syscall(NR_OPEN, (long)"/usr/data/r3dev/preload.log",
                              O_WRONLY | O_CREAT | O_APPEND, 0644);
    }
}

static void log_open(const char *path) {
    open_log();
    char buf[512];
    char *p = buf;
    const char *tag = "open ";
    while (*tag) *p++ = *tag++;
    p = put_str(p, path);
    log_line(buf, p);
}

static void log_ioctl(int fd, unsigned long req, long arg, long ret) {
    open_log();
    char buf[200];
    char *p = buf;
    const char *t1 = "ioctl fd=";
    while (*t1) *p++ = *t1++;
    p = put_dec(p, fd);
    const char *t2 = " req=";
    while (*t2) *p++ = *t2++;
    p = put_hex(p, req);
    const char *t3 = " arg=";
    while (*t3) *p++ = *t3++;
    p = put_hex(p, (unsigned long)arg);
    const char *t4 = " ret=";
    while (*t4) *p++ = *t4++;
    p = put_dec(p, ret);
    log_line(buf, p);
}

// ---------- raw syscall wrappers ----------

int open(const char *path, int flags, ...) {
    va_list ap;
    va_start(ap, flags);
    long mode = va_arg(ap, long);
    va_end(ap);
    log_open(path);
    return (int)syscall(NR_OPEN, (long)path, flags, mode);
}

int open64(const char *path, int flags, ...) {
    va_list ap;
    va_start(ap, flags);
    long mode = va_arg(ap, long);
    va_end(ap);
    log_open(path);
    return (int)syscall(NR_OPEN, (long)path, flags, mode);
}

int openat(int dirfd, const char *path, int flags, ...) {
    va_list ap;
    va_start(ap, flags);
    long mode = va_arg(ap, long);
    va_end(ap);
    log_open(path);
    return (int)syscall(NR_OPENAT, dirfd, (long)path, flags, mode);
}

int openat64(int dirfd, const char *path, int flags, ...) {
    va_list ap;
    va_start(ap, flags);
    long mode = va_arg(ap, long);
    va_end(ap);
    log_open(path);
    return (int)syscall(NR_OPENAT, dirfd, (long)path, flags, mode);
}

int ioctl(int fd, unsigned long req, ...) {
    va_list ap;
    va_start(ap, req);
    long arg = va_arg(ap, long);
    va_end(ap);
    long r = syscall(NR_IOCTL, fd, (long)req, arg);
    log_ioctl(fd, req, arg, r);
    return (int)r;
}

// ---------- libasound wrappers ----------

typedef struct snd_pcm snd_pcm_t;
typedef struct snd_pcm_hw_params snd_pcm_hw_params_t;
typedef struct snd_pcm_sw_params snd_pcm_sw_params_t;
typedef struct snd_pcm_channel_area {
    void *addr;
    unsigned int first;
    unsigned int step;
} snd_pcm_channel_area_t;
typedef unsigned long snd_pcm_uframes_t;
typedef long snd_pcm_sframes_t;
typedef struct snd_mixer snd_mixer_t;
typedef struct snd_mixer_elem snd_mixer_elem_t;
typedef struct snd_mixer_selem_id snd_mixer_selem_id_t;
typedef struct snd_ctl snd_ctl_t;
typedef struct snd_ctl_elem_value snd_ctl_elem_value_t;

#define FN(ret, name, args) \
    typedef ret (*fn_##name##_t) args; \
    static fn_##name##_t real_##name; \
    static fn_##name##_t get_##name(void) { \
        if (!real_##name) \
            real_##name = (fn_##name##_t)dlsym(RTLD_NEXT, #name); \
        return real_##name; \
    }

FN(int, snd_pcm_open, (snd_pcm_t **pcm, const char *name, int stream, int mode))
FN(int, snd_pcm_close, (snd_pcm_t *pcm))
FN(int, snd_pcm_hw_params_any, (snd_pcm_t *p, snd_pcm_hw_params_t *h))
FN(int, snd_pcm_hw_params_set_access, (snd_pcm_t *p, snd_pcm_hw_params_t *h, int v))
FN(int, snd_pcm_hw_params_set_format, (snd_pcm_t *p, snd_pcm_hw_params_t *h, int v))
FN(int, snd_pcm_hw_params_set_channels, (snd_pcm_t *p, snd_pcm_hw_params_t *h, unsigned v))
FN(int, snd_pcm_hw_params_set_rate_near, (snd_pcm_t *p, snd_pcm_hw_params_t *h, unsigned *v, int *dir))
FN(int, snd_pcm_hw_params_set_rate, (snd_pcm_t *p, snd_pcm_hw_params_t *h, unsigned v, int dir))
FN(int, snd_pcm_hw_params_set_period_size_near, (snd_pcm_t *p, snd_pcm_hw_params_t *h, snd_pcm_uframes_t *v, int *dir))
FN(int, snd_pcm_hw_params_set_buffer_size_near, (snd_pcm_t *p, snd_pcm_hw_params_t *h, snd_pcm_uframes_t *v))
FN(int, snd_pcm_hw_params, (snd_pcm_t *p, snd_pcm_hw_params_t *h))
FN(int, snd_pcm_hw_params_get_rate, (const snd_pcm_hw_params_t *h, unsigned *v, int *dir))
FN(int, snd_pcm_hw_params_get_format, (const snd_pcm_hw_params_t *h, int *v))
FN(int, snd_pcm_hw_params_get_channels, (const snd_pcm_hw_params_t *h, unsigned *v))
FN(int, snd_pcm_hw_params_get_period_size, (const snd_pcm_hw_params_t *h, snd_pcm_uframes_t *v, int *dir))
FN(int, snd_pcm_hw_params_get_buffer_size, (const snd_pcm_hw_params_t *h, snd_pcm_uframes_t *v))
FN(int, snd_pcm_set_params, (snd_pcm_t *p, int format, int access, unsigned channels, unsigned rate, int soft_resample, unsigned latency))
FN(int, snd_pcm_sw_params_current, (snd_pcm_t *p, snd_pcm_sw_params_t *s))
FN(int, snd_pcm_sw_params_set_start_threshold, (snd_pcm_t *p, snd_pcm_sw_params_t *s, snd_pcm_uframes_t v))
FN(int, snd_pcm_sw_params_set_avail_min, (snd_pcm_t *p, snd_pcm_sw_params_t *s, snd_pcm_uframes_t v))
FN(int, snd_pcm_sw_params, (snd_pcm_t *p, snd_pcm_sw_params_t *s))
FN(int, snd_pcm_prepare, (snd_pcm_t *p))
FN(int, snd_pcm_start, (snd_pcm_t *p))
FN(int, snd_pcm_pause, (snd_pcm_t *p, int enable))
FN(int, snd_pcm_drain, (snd_pcm_t *p))
FN(int, snd_pcm_drop, (snd_pcm_t *p))
FN(snd_pcm_sframes_t, snd_pcm_writei, (snd_pcm_t *p, const void *buf, snd_pcm_uframes_t size))
FN(snd_pcm_sframes_t, snd_pcm_mmap_begin, (snd_pcm_t *p, const snd_pcm_channel_area_t **areas, snd_pcm_uframes_t *offset, snd_pcm_uframes_t *frames))
FN(snd_pcm_sframes_t, snd_pcm_mmap_commit, (snd_pcm_t *p, snd_pcm_uframes_t offset, snd_pcm_uframes_t frames))
FN(int, snd_mixer_open, (snd_mixer_t **m, int mode))
FN(int, snd_mixer_attach, (snd_mixer_t *m, const char *name))
FN(int, snd_mixer_selem_register, (snd_mixer_t *m, void *opts, void **classp))
FN(int, snd_mixer_load, (snd_mixer_t *m))
FN(int, snd_mixer_selem_id_set_name, (snd_mixer_selem_id_t *id, const char *name))
FN(int, snd_mixer_selem_set_playback_volume, (snd_mixer_elem_t *e, int ch, long v))
FN(int, snd_mixer_selem_set_playback_switch, (snd_mixer_elem_t *e, int ch, int v))
FN(int, snd_ctl_open, (snd_ctl_t **c, const char *name, int mode))
FN(int, snd_ctl_elem_write, (snd_ctl_t *c, snd_ctl_elem_value_t *v))

int snd_pcm_open(snd_pcm_t **pcm, const char *name, int stream, int mode) {
    fn_snd_pcm_open_t f = get_snd_pcm_open();
    int r = f ? f(pcm, name, stream, mode) : -1;
    alog_str("alsa snd_pcm_open name", name ? name : "(null)");
    alog_pair3("alsa snd_pcm_open stream,mode,ret", stream, mode, r);
    return r;
}

int snd_pcm_close(snd_pcm_t *pcm) {
    fn_snd_pcm_close_t f = get_snd_pcm_close();
    int r = f ? f(pcm) : -1;
    alog2("alsa snd_pcm_close ret", r);
    return r;
}

int snd_pcm_hw_params_any(snd_pcm_t *p, snd_pcm_hw_params_t *h) {
    fn_snd_pcm_hw_params_any_t f = get_snd_pcm_hw_params_any();
    return f ? f(p, h) : -1;
}

int snd_pcm_hw_params_set_access(snd_pcm_t *p, snd_pcm_hw_params_t *h, int v) {
    fn_snd_pcm_hw_params_set_access_t f = get_snd_pcm_hw_params_set_access();
    int r = f ? f(p, h, v) : -1;
    alog_pair("alsa access,ret", v, r);
    return r;
}

int snd_pcm_hw_params_set_format(snd_pcm_t *p, snd_pcm_hw_params_t *h, int v) {
    fn_snd_pcm_hw_params_set_format_t f = get_snd_pcm_hw_params_set_format();
    int r = f ? f(p, h, v) : -1;
    alog_pair("alsa format,ret", v, r);
    return r;
}

int snd_pcm_hw_params_set_channels(snd_pcm_t *p, snd_pcm_hw_params_t *h, unsigned v) {
    fn_snd_pcm_hw_params_set_channels_t f = get_snd_pcm_hw_params_set_channels();
    int r = f ? f(p, h, v) : -1;
    alog_pair("alsa channels,ret", v, r);
    return r;
}

int snd_pcm_hw_params_set_rate_near(snd_pcm_t *p, snd_pcm_hw_params_t *h, unsigned *v, int *dir) {
    fn_snd_pcm_hw_params_set_rate_near_t f = get_snd_pcm_hw_params_set_rate_near();
    unsigned want = v ? *v : 0;
    int r = f ? f(p, h, v, dir) : -1;
    alog_pair3("alsa rate_near want,gottn,ret", want, v ? *v : -1, r);
    return r;
}

int snd_pcm_hw_params_set_rate(snd_pcm_t *p, snd_pcm_hw_params_t *h, unsigned v, int dir) {
    fn_snd_pcm_hw_params_set_rate_t f = get_snd_pcm_hw_params_set_rate();
    int r = f ? f(p, h, v, dir) : -1;
    alog_pair("alsa rate,ret", v, r);
    return r;
}

int snd_pcm_hw_params_set_period_size_near(snd_pcm_t *p, snd_pcm_hw_params_t *h, snd_pcm_uframes_t *v, int *dir) {
    fn_snd_pcm_hw_params_set_period_size_near_t f = get_snd_pcm_hw_params_set_period_size_near();
    snd_pcm_uframes_t want = v ? *v : 0;
    int r = f ? f(p, h, v, dir) : -1;
    alog_pair3("alsa period_size_near want,gottn,ret", (long)want, v ? (long)*v : -1, r);
    return r;
}

int snd_pcm_hw_params_set_buffer_size_near(snd_pcm_t *p, snd_pcm_hw_params_t *h, snd_pcm_uframes_t *v) {
    fn_snd_pcm_hw_params_set_buffer_size_near_t f = get_snd_pcm_hw_params_set_buffer_size_near();
    snd_pcm_uframes_t want = v ? *v : 0;
    int r = f ? f(p, h, v) : -1;
    alog_pair3("alsa buffer_size_near want,gottn,ret", (long)want, v ? (long)*v : -1, r);
    return r;
}

int snd_pcm_hw_params(snd_pcm_t *p, snd_pcm_hw_params_t *h) {
    fn_snd_pcm_hw_params_t f = get_snd_pcm_hw_params();
    int r = f ? f(p, h) : -1;
    alog2("alsa hw_params ret", r);
    if (r == 0) {
        unsigned rate = 0; int fmt = -1; unsigned ch = 0;
        snd_pcm_uframes_t per = 0, buf = 0; int dir = 0;
        fn_snd_pcm_hw_params_get_rate_t g1 = get_snd_pcm_hw_params_get_rate();
        fn_snd_pcm_hw_params_get_format_t g2 = get_snd_pcm_hw_params_get_format();
        fn_snd_pcm_hw_params_get_channels_t g3 = get_snd_pcm_hw_params_get_channels();
        fn_snd_pcm_hw_params_get_period_size_t g4 = get_snd_pcm_hw_params_get_period_size();
        fn_snd_pcm_hw_params_get_buffer_size_t g5 = get_snd_pcm_hw_params_get_buffer_size();
        if (g1) g1(h, &rate, &dir);
        if (g2) g2(h, &fmt);
        if (g3) g3(h, &ch);
        if (g4) g4(h, &per, &dir);
        if (g5) g5(h, &buf);
        alog_pair3("alsa final rate,format,channels", rate, fmt, ch);
        alog_pair("alsa final period,buffer", (long)per, (long)buf);
    }
    return r;
}

int snd_pcm_set_params(snd_pcm_t *p, int format, int access, unsigned channels, unsigned rate, int soft_resample, unsigned latency) {
    fn_snd_pcm_set_params_t f = get_snd_pcm_set_params();
    int r = f ? f(p, format, access, channels, rate, soft_resample, latency) : -1;
    alog_pair3("alsa set_params format,access,channels", format, access, channels);
    alog_pair3("alsa set_params rate,soft_resample,latency", rate, soft_resample, latency);
    alog2("alsa set_params ret", r);
    return r;
}

int snd_pcm_sw_params_current(snd_pcm_t *p, snd_pcm_sw_params_t *s) {
    fn_snd_pcm_sw_params_current_t f = get_snd_pcm_sw_params_current();
    return f ? f(p, s) : -1;
}

int snd_pcm_sw_params_set_start_threshold(snd_pcm_t *p, snd_pcm_sw_params_t *s, snd_pcm_uframes_t v) {
    fn_snd_pcm_sw_params_set_start_threshold_t f = get_snd_pcm_sw_params_set_start_threshold();
    int r = f ? f(p, s, v) : -1;
    alog_pair("alsa start_threshold,ret", (long)v, r);
    return r;
}

int snd_pcm_sw_params_set_avail_min(snd_pcm_t *p, snd_pcm_sw_params_t *s, snd_pcm_uframes_t v) {
    fn_snd_pcm_sw_params_set_avail_min_t f = get_snd_pcm_sw_params_set_avail_min();
    int r = f ? f(p, s, v) : -1;
    alog_pair("alsa avail_min,ret", (long)v, r);
    return r;
}

int snd_pcm_sw_params(snd_pcm_t *p, snd_pcm_sw_params_t *s) {
    fn_snd_pcm_sw_params_t f = get_snd_pcm_sw_params();
    int r = f ? f(p, s) : -1;
    alog2("alsa sw_params ret", r);
    return r;
}

int snd_pcm_prepare(snd_pcm_t *p) {
    fn_snd_pcm_prepare_t f = get_snd_pcm_prepare();
    int r = f ? f(p) : -1;
    alog2("alsa prepare ret", r);
    return r;
}

int snd_pcm_start(snd_pcm_t *p) {
    fn_snd_pcm_start_t f = get_snd_pcm_start();
    int r = f ? f(p) : -1;
    alog2("alsa start ret", r);
    return r;
}

int snd_pcm_pause(snd_pcm_t *p, int enable) {
    fn_snd_pcm_pause_t f = get_snd_pcm_pause();
    int r = f ? f(p, enable) : -1;
    alog_pair("alsa pause enable,ret", enable, r);
    return r;
}

int snd_pcm_drain(snd_pcm_t *p) {
    fn_snd_pcm_drain_t f = get_snd_pcm_drain();
    int r = f ? f(p) : -1;
    alog2("alsa drain ret", r);
    return r;
}

int snd_pcm_drop(snd_pcm_t *p) {
    fn_snd_pcm_drop_t f = get_snd_pcm_drop();
    int r = f ? f(p) : -1;
    alog2("alsa drop ret", r);
    return r;
}

static int writei_count = 0;

snd_pcm_sframes_t snd_pcm_writei(snd_pcm_t *p, const void *buf, snd_pcm_uframes_t size) {
    fn_snd_pcm_writei_t f = get_snd_pcm_writei();
    snd_pcm_sframes_t r = f ? f(p, buf, size) : -1;
    writei_count++;
    if (writei_count <= 4 || (writei_count % 200) == 0)
        alog_pair3("alsa writei n,size,ret", writei_count, (long)size, (long)r);
    return r;
}

snd_pcm_sframes_t snd_pcm_mmap_begin(snd_pcm_t *p, const snd_pcm_channel_area_t **areas, snd_pcm_uframes_t *offset, snd_pcm_uframes_t *frames) {
    fn_snd_pcm_mmap_begin_t f = get_snd_pcm_mmap_begin();
    snd_pcm_sframes_t r = f ? f(p, areas, offset, frames) : -1;
    alog_pair("alsa mmap_begin frames,want", (long)r, frames ? (long)*frames : -1);
    if (areas && areas[0]) alog_hex("alsa mmap_begin area0", (unsigned long)areas[0]->addr);
    return r;
}

snd_pcm_sframes_t snd_pcm_mmap_commit(snd_pcm_t *p, snd_pcm_uframes_t offset, snd_pcm_uframes_t frames) {
    fn_snd_pcm_mmap_commit_t f = get_snd_pcm_mmap_commit();
    snd_pcm_sframes_t r = f ? f(p, offset, frames) : -1;
    alog_pair("alsa mmap_commit frames,ret", (long)frames, (long)r);
    return r;
}

int snd_mixer_open(snd_mixer_t **m, int mode) {
    fn_snd_mixer_open_t f = get_snd_mixer_open();
    int r = f ? f(m, mode) : -1;
    alog_pair("alsa mixer_open mode,ret", mode, r);
    return r;
}

int snd_mixer_attach(snd_mixer_t *m, const char *name) {
    fn_snd_mixer_attach_t f = get_snd_mixer_attach();
    int r = f ? f(m, name) : -1;
    alog_str("alsa mixer_attach name", name ? name : "(null)");
    alog2("alsa mixer_attach ret", r);
    return r;
}

int snd_mixer_selem_register(snd_mixer_t *m, void *opts, void **classp) {
    fn_snd_mixer_selem_register_t f = get_snd_mixer_selem_register();
    return f ? f(m, opts, classp) : -1;
}

int snd_mixer_load(snd_mixer_t *m) {
    fn_snd_mixer_load_t f = get_snd_mixer_load();
    int r = f ? f(m) : -1;
    alog2("alsa mixer_load ret", r);
    return r;
}

int snd_mixer_selem_id_set_name(snd_mixer_selem_id_t *id, const char *name) {
    fn_snd_mixer_selem_id_set_name_t f = get_snd_mixer_selem_id_set_name();
    int r = f ? f(id, name) : -1;
    alog_str("alsa selem name", name ? name : "(null)");
    return r;
}

int snd_mixer_selem_set_playback_volume(snd_mixer_elem_t *e, int ch, long v) {
    fn_snd_mixer_selem_set_playback_volume_t f = get_snd_mixer_selem_set_playback_volume();
    int r = f ? f(e, ch, v) : -1;
    alog_pair3("alsa selem_volume ch,val,ret", ch, v, r);
    return r;
}

int snd_mixer_selem_set_playback_switch(snd_mixer_elem_t *e, int ch, int v) {
    fn_snd_mixer_selem_set_playback_switch_t f = get_snd_mixer_selem_set_playback_switch();
    int r = f ? f(e, ch, v) : -1;
    alog_pair3("alsa selem_switch ch,val,ret", ch, v, r);
    return r;
}

int snd_ctl_open(snd_ctl_t **c, const char *name, int mode) {
    fn_snd_ctl_open_t f = get_snd_ctl_open();
    int r = f ? f(c, name, mode) : -1;
    alog_str("alsa ctl_open name", name ? name : "(null)");
    alog2("alsa ctl_open ret", r);
    return r;
}

int snd_ctl_elem_write(snd_ctl_t *c, snd_ctl_elem_value_t *v) {
    fn_snd_ctl_elem_write_t f = get_snd_ctl_elem_write();
    int r = f ? f(c, v) : -1;
    alog2("alsa ctl_elem_write ret", r);
    return r;
}

__attribute__((constructor)) static void on_load(void) {
    log_fd = (int)syscall(NR_OPEN, (long)"/usr/data/r3dev/preload.log",
                          O_WRONLY | O_CREAT | O_APPEND, 0644);
    char buf[64];
    char *p = buf;
    const char *t = "preload_alsa loaded\n";
    while (*t) *p++ = *t++;
    log_write(buf, p - buf);
}
