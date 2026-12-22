/* r3player: initial custom frontend for the HiBy R3 PRO II.
 * Framebuffer: 480x720 XRGB8888, 480x1440 virtual (double buffered, FBIOPAN_DISPLAY).
 * Input: /dev/input/event1 touch (gt9xx), event0 gpio keys, event2 adc keys.
 */
#include <alsa/asoundlib.h>
#include <errno.h>
#include <fcntl.h>
#include <linux/fb.h>
#include <linux/input.h>
#include <math.h>
#include <pthread.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/select.h>
#include <time.h>
#include <unistd.h>

#define BL_PATH "/sys/class/backlight/backlight_pwm0/brightness"
#define BL_ON 85

static int fb_fd = -1;
static struct fb_var_screeninfo v;
static struct fb_fix_screeninfo f;
static uint32_t *map;
static int front = 0;
static int bl_fd = -1;

static int playing = 1;
static int progress = 0;      /* 0..1000 */
static int volume = 50;       /* 0..100 */
static int volume_until = 0;  /* clock seconds to show the overlay */
static int bl_on = 1;

static volatile sig_atomic_t quit;

static snd_pcm_t *pcm;
static snd_mixer_t *mixer;
static pthread_t audio_tid;

static void on_signal(int sig) { (void)sig; quit = 1; }

static snd_mixer_elem_t *mixer_find(const char *name)
{
    if (!mixer) return NULL;
    for (snd_mixer_elem_t *e = snd_mixer_first_elem(mixer); e; e = snd_mixer_elem_next(e))
        if (strcmp(snd_mixer_selem_get_name(e), name) == 0)
            return e;
    return NULL;
}

static void mixer_set_volume(int v)
{
    snd_mixer_elem_t *e;
    long val = (long)v * 255 / 100;
    if ((e = mixer_find("Left")) != NULL)
        snd_mixer_selem_set_playback_volume_all(e, val);
    if ((e = mixer_find("Right")) != NULL)
        snd_mixer_selem_set_playback_volume_all(e, val);
}

static void mixer_init(void)
{
    if (snd_mixer_open(&mixer, 0) < 0) return;
    if (snd_mixer_attach(mixer, "hw:0") < 0 ||
        snd_mixer_selem_register(mixer, NULL, NULL) < 0 ||
        snd_mixer_load(mixer) < 0) {
        snd_mixer_close(mixer);
        mixer = NULL;
        return;
    }
    snd_mixer_elem_t *e;
    if ((e = mixer_find("Mute Output")) != NULL)
        snd_mixer_selem_set_playback_switch_all(e, 0);
    if ((e = mixer_find("Soft Mute")) != NULL)
        snd_mixer_selem_set_playback_switch_all(e, 0);
    mixer_set_volume(volume);
}

static void *audio_thread(void *arg)
{
    (void)arg;
    snd_pcm_hw_params_t *hw;
    snd_pcm_hw_params_alloca(&hw);

    if (snd_pcm_open(&pcm, "hw:0,0", SND_PCM_STREAM_PLAYBACK, 0) < 0) {
        perror("snd_pcm_open");
        return NULL;
    }
    snd_pcm_hw_params_any(pcm, hw);
    snd_pcm_hw_params_set_access(pcm, hw, SND_PCM_ACCESS_RW_INTERLEAVED);
    snd_pcm_hw_params_set_format(pcm, hw, SND_PCM_FORMAT_S16_LE);
    snd_pcm_hw_params_set_channels(pcm, hw, 2);
    unsigned rate = 44100;
    int dir = 0;
    snd_pcm_hw_params_set_rate_near(pcm, hw, &rate, &dir);
    snd_pcm_uframes_t period = 1024;
    snd_pcm_hw_params_set_period_size_near(pcm, hw, &period, &dir);
    snd_pcm_hw_params(pcm, hw);
    snd_pcm_prepare(pcm);

    short buf[1024 * 2];
    double phase = 0.0;

    while (!quit) {
        int amp = playing ? volume * 80 : 0;
        for (int i = 0; i < 1024; i++) {
            short s = 0;
            if (playing) {
                s = (short)(amp * sin(phase));
                phase += 2.0 * M_PI * 440.0 / (double)rate;
                if (phase > 2.0 * M_PI) phase -= 2.0 * M_PI;
            }
            buf[2 * i] = s;
            buf[2 * i + 1] = s;
        }
        snd_pcm_sframes_t n = snd_pcm_writei(pcm, buf, 1024);
        if (n < 0) {
            snd_pcm_prepare(pcm);
            usleep(10000);
        }
    }
    snd_pcm_close(pcm);
    return NULL;
}

static int valid_fb(const struct fb_var_screeninfo *v, const struct fb_fix_screeninfo *f)
{
    return v->xres == 480 && v->yres == 720 &&
           v->xres_virtual == 480 && v->yres_virtual == 1440 &&
           v->xoffset == 0 && (v->yoffset == 0 || v->yoffset == 720) &&
           v->bits_per_pixel == 32 && v->transp.length == 0 &&
           v->red.offset == 16 && v->green.offset == 8 && v->blue.offset == 0 &&
           v->red.length == 8 && v->green.length == 8 && v->blue.length == 8 &&
           !(v->red.msb_right | v->green.msb_right | v->blue.msb_right) &&
           f->line_length == 480 * sizeof(uint32_t) &&
           f->smem_len >= f->line_length * v->yres_virtual;
}

static uint32_t *buf_ptr(int buf)
{
    return map + (size_t)buf * v.xres * v.yres;
}

static unsigned long now_ms(void)
{
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (unsigned long)ts.tv_sec * 1000 + ts.tv_nsec / 1000000;
}

static int fb_flip(int buf)
{
    v.yoffset = (unsigned)buf * v.yres;
    return ioctl(fb_fd, FBIOPAN_DISPLAY, &v) == 0;
}

static void fill_rect(uint32_t *p, int x, int y, int w, int h, uint32_t color)
{
    if (x < 0) { w += x; x = 0; }
    if (y < 0) { h += y; y = 0; }
    if (x + w > (int)v.xres) w = (int)v.xres - x;
    if (y + h > (int)v.yres) h = (int)v.yres - y;
    if (w <= 0 || h <= 0) return;
    for (int j = 0; j < h; j++) {
        uint32_t *row = p + (size_t)(y + j) * v.xres + x;
        for (int i = 0; i < w; i++)
            row[i] = color;
    }
}

static void fill_circle(uint32_t *p, int cx, int cy, int r, uint32_t color)
{
    for (int dy = -r; dy <= r; dy++) {
        int dx = 0;
        while ((dx + 1) * (dx + 1) + dy * dy <= r * r) dx++;
        fill_rect(p, cx - dx, cy + dy, 2 * dx + 1, 1, color);
    }
}

static void set_pixel(uint32_t *p, int x, int y, uint32_t c)
{
    if (x >= 0 && x < (int)v.xres && y >= 0 && y < (int)v.yres)
        p[(size_t)y * v.xres + x] = c;
}

static void fill_triangle(uint32_t *p, int x0, int y0, int size, uint32_t c)
{
    for (int y = 0; y < size; y++) {
        int half = size / 2 - y / 3;
        if (half < 0) half = 0;
        for (int x = 0; x <= size - y; x++)
            set_pixel(p, x0 + x, y0 + y, c);
    }
}

static void draw_ui(uint32_t *p)
{
    const uint32_t bg = 0x080808;      /* near black */
    const uint32_t bar = 0x181c18;     /* header */
    const uint32_t accent = 0x00ff00;  /* green */
    const uint32_t dim = 0x424142;
    const uint32_t white = 0xffffff;

    fill_rect(p, 0, 0, v.xres, v.yres, bg);
    fill_rect(p, 0, 0, v.xres, 64, bar);
    fill_rect(p, 0, 64, v.xres, 2, accent);

    /* artwork placeholder */
    fill_rect(p, 120, 120, 240, 240, dim);
    fill_rect(p, 132, 132, 216, 216, bg);

    /* play / pause button */
    if (playing) {
        fill_triangle(p, 222, 222, 36, accent);
        fill_rect(p, 258, 222, 6, 36, accent);
    } else {
        fill_rect(p, 214, 224, 16, 32, white);
        fill_rect(p, 250, 224, 16, 32, white);
    }

    /* progress */
    fill_rect(p, 60, 600, 360, 6, dim);
    fill_rect(p, 60, 600, 360 * progress / 1000, 6, accent);
    fill_circle(p, 60 + 360 * progress / 1000, 603, 8, accent);

    if (volume_until > 0 && (int)(now_ms() / 1000) <= volume_until) {
        fill_rect(p, 150, 520, 180, 24, dim);
        fill_rect(p, 150, 520, 180 * volume / 100, 24, accent);
    }
}

static void render(void)
{
    int back = front ^ 1;
    draw_ui(buf_ptr(back));
    if (fb_flip(back))
        front = back;
}

static void bl_set(int value)
{
    if (bl_fd < 0) {
        bl_fd = open(BL_PATH, O_WRONLY);
        if (bl_fd < 0) return;
    }
    char tmp[8];
    int n = snprintf(tmp, sizeof tmp, "%d\n", value);
    lseek(bl_fd, 0, SEEK_SET);
    if (write(bl_fd, tmp, (size_t)n) < 0)
        perror("backlight");
}

static void handle_key(int code)
{
    switch (code) {
    case KEY_PLAYPAUSE:
        playing = !playing;
        break;
    case KEY_NEXTSONG:
    case KEY_PREVIOUSSONG:
        progress = 0;
        break;
    case KEY_VOLUMEUP:
        if (volume < 100) volume += 5;
        mixer_set_volume(volume);
        volume_until = (int)(now_ms() / 1000) + 2;
        break;
    case KEY_VOLUMEDOWN:
        if (volume > 0) volume -= 5;
        mixer_set_volume(volume);
        volume_until = (int)(now_ms() / 1000) + 2;
        break;
    case KEY_POWER:
        bl_on = !bl_on;
        bl_set(bl_on ? BL_ON : 0);
        break;
    }
}

int main(void)
{
    signal(SIGINT, on_signal);
    signal(SIGTERM, on_signal);

    fb_fd = open("/dev/fb0", O_RDWR);
    if (fb_fd < 0) { perror("/dev/fb0"); return 1; }
    if (ioctl(fb_fd, FBIOGET_VSCREENINFO, &v) || ioctl(fb_fd, FBIOGET_FSCREENINFO, &f)) {
        perror("fb ioctl");
        return 1;
    }
    if (!valid_fb(&v, &f)) {
        fprintf(stderr, "r3player requires 480x720 XRGB8888 with two tightly packed pages\n");
        return 1;
    }
    size_t bytes = (size_t)f.line_length * v.yres_virtual;
    map = mmap(NULL, bytes, PROT_READ | PROT_WRITE, MAP_SHARED, fb_fd, 0);
    if (map == MAP_FAILED) { perror("mmap"); return 1; }

    bl_set(BL_ON);
    mixer_init();
    pthread_create(&audio_tid, NULL, audio_thread, NULL);

    /* Paint the hidden page first, even if the kernel left page 1 visible. */
    front = (int)(v.yoffset / v.yres);
    render();

    int fds[3];
    fds[0] = open("/dev/input/event1", O_RDONLY | O_NONBLOCK); /* touch */
    fds[1] = open("/dev/input/event0", O_RDONLY | O_NONBLOCK); /* gpio keys */
    fds[2] = open("/dev/input/event2", O_RDONLY | O_NONBLOCK); /* adc keys */
    for (int i = 0; i < 3; i++)
        if (fds[i] < 0) perror("input");

    int touch_down = 0, sx = 0, sy = 0, cx = 0, cy = 0;
    unsigned long next_tick = now_ms() + 200;

    while (!quit) {
        fd_set set;
        FD_ZERO(&set);
        int maxfd = -1;
        for (int i = 0; i < 3; i++) {
            if (fds[i] >= 0) { FD_SET(fds[i], &set); if (fds[i] > maxfd) maxfd = fds[i]; }
        }
        struct timeval tv = { 0, 200000 };
        int rc = select(maxfd + 1, &set, NULL, NULL, &tv);
        if (rc < 0 && errno != EINTR) break;

        int dirty = 0;
        for (int i = 0; i < 3; i++) {
            if (fds[i] < 0 || !FD_ISSET(fds[i], &set)) continue;
            struct input_event ev;
            while (read(fds[i], &ev, sizeof ev) == (ssize_t)sizeof ev) {
                if (ev.type == EV_ABS) {
                    if (ev.code == ABS_MT_POSITION_X) cx = ev.value;
                    else if (ev.code == ABS_MT_POSITION_Y) cy = ev.value;
                } else if (ev.type == EV_KEY && ev.code == BTN_TOUCH) {
                    if (ev.value) {
                        touch_down = 1; sx = cx; sy = cy;
                    } else if (touch_down) {
                        touch_down = 0;
                        int dx = cx - sx, dy = cy - sy;
                        if (dx * dx + dy * dy < 30 * 30 && sx > 100 && sx < 380 &&
                            sy > 160 && sy < 400) {
                            playing = !playing;
                            dirty = 1;
                        }
                    }
                } else if (ev.type == EV_KEY) {
                    handle_key(ev.code);
                    dirty = 1;
                }
            }
        }

        unsigned long t = now_ms();
        if (t >= next_tick) {
            next_tick = t + 200;
            if (playing) {
                progress += 4;
                if (progress > 1000) progress = 0;
            }
            dirty = 1;
        }
        if (dirty) render();
    }

    quit = 1;
    pthread_join(audio_tid, NULL);
    if (mixer) snd_mixer_close(mixer);
    bl_set(BL_ON);
    munmap(map, bytes);
    close(fb_fd);
    return 0;
}
