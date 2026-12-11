#include <math.h>
#include <stdio.h>
#include <sys/utsname.h>
#include <unistd.h>

int main(int argc, char **argv)
{
    struct utsname u;

    if (uname(&u) == 0)
        printf("uname: %s %s %s\n", u.sysname, u.release, u.machine);
    printf("uid=%d\n", (int)getuid());
    printf("sqrt(2)=%.6f\n", sqrt(2.0));
    printf("argc=%d argv[0]=%s\n", argc, argv[0]);
    return 0;
}
