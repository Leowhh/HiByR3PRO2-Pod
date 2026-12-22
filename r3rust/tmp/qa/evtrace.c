/* Only for multi-leg QA gestures. The frozen performance injector is unchanged.
 * Arguments: initial x y, then groups of (target x y, elapsed ms, move count).
 * A zero count pauses without dropping the contact. */
#define main r3_single_gesture
#include "evinj.c"
#undef main

static int number(const char *s, long limit) {
    char *end = NULL;
    long x = strtol(s, &end, 10);
    if (end == s || *end || x < 0 || x > limit) exit(2);
    return (int)x;
}
int main(int argc, char **argv) {
    if (argc < 7 || (argc - 3) % 4 || argc > 67) return 2;
    int x = number(argv[1], 479), y = number(argv[2], 719);
    int px = x, py = y;
    /* Validate every point before emitting a down. */
    for (int a = 3; a < argc; a += 4) {
        int dx = number(argv[a], 479), dy = number(argv[a+1], 719);
        int duration = number(argv[a+2], 3000), count = number(argv[a+3], 300);
        if (!duration || (!count && (dx != px || dy != py))) return 2;
        px = dx; py = dy;
    }
    const char *path = getenv("QA_TRACE_OUT");
    fd = open(path ? path : "/dev/input/event1", O_WRONLY);
    if (fd < 0) return 3;
    printf("TRACE down %llu %d %d\n", mono_us(), x, y);
    down(x, y);
    for (int a = 3; a < argc; a += 4) {
        int dx = atoi(argv[a]), dy = atoi(argv[a+1]);
        int duration = atoi(argv[a+2]), count = atoi(argv[a+3]);
        if (!count) wait_us((long)duration * 1000);
        for (int i = 1; i <= count; ++i) {
            wait_us((long)duration * 1000 / count);
            move(x + (dx - x) * i / count, y + (dy - y) * i / count);
        }
        x = dx; y = dy;
        printf("TRACE leg %llu %d %d %d\n", mono_us(), x, y, count);
    }
    up(x, y);
    printf("TRACE up %llu %d %d\n", mono_us(), x, y);
    close(fd);
    return 0;
}
