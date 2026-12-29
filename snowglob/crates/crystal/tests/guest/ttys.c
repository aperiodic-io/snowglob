// What terminals hold for a program that neither reads what it typed nor what it printed is memory of the machine.
#define _GNU_SOURCE
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <termios.h>
#include <unistd.h>
int main(void) {
    static char d[4096];
    memset(d, 'x', sizeof d);
    long held = 0;
    int n = 0;
    for (; n < 200; n++) {
        int m = posix_openpt(O_RDWR | O_NOCTTY);
        if (m < 0 || grantpt(m) || unlockpt(m)) break;
        int s = open(ptsname(m), O_RDWR | O_NOCTTY);
        struct termios t;
        tcgetattr(s, &t), cfmakeraw(&t), tcsetattr(s, TCSANOW, &t);
        fcntl(m, F_SETFL, O_NONBLOCK), fcntl(s, F_SETFL, O_NONBLOCK);
        long k;
        for (int i = 0; i < 64 && (k = write(m, d, sizeof d)) > 0; i++) held += k;
        for (int i = 0; i < 64 && (k = write(s, d, sizeof d)) > 0; i++) held += k;
    }
    printf("%d %ld\n", n, held >> 20);
    // The last one still takes a line in each direction.
    int m = posix_openpt(O_RDWR | O_NOCTTY);
    grantpt(m), unlockpt(m);
    int s = open(ptsname(m), O_RDWR | O_NOCTTY);
    printf("a new one: %zd %zd\n", write(m, "hi\n", 3), write(s, "ok\n", 3));
    return 0;
}
