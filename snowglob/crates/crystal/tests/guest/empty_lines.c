// An end-of-file character on an empty line is a line of no bytes. It takes room like one byte, or a program could have
// the terminal keep any number of them. Run here and on Linux.
#define _GNU_SOURCE
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
int main(void) {
    int m = posix_openpt(O_RDWR | O_NOCTTY);
    grantpt(m), unlockpt(m);
    int s = open(ptsname(m), O_RDWR | O_NOCTTY);
    fcntl(m, F_SETFL, O_NONBLOCK), fcntl(s, F_SETFL, O_NONBLOCK);
    static char d[4096], b[100];
    memset(d, 4, sizeof d);
    long taken = 0, n;
    for (int i = 0; i < 1024 && (n = write(m, d, sizeof d)) > 0; i++) taken += n;
    usleep(100000);
    printf("4 MB of ^D: %s\n", s >= 0 && taken < 1 << 20 ? "not all taken" : "all taken");
    long lines = 0;
    while (lines < 1 << 22 && read(s, b, sizeof b) == 0) lines++;
    printf("an empty line is read: %d, then room again: %d\n", lines > 0, write(m, "x\n", 2) == 2);
    usleep(100000);
    printf("and the text after: %zd\n", read(s, b, sizeof b));
    return 0;
}
