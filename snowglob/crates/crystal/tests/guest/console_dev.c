// What a program on a terminal of the host reads of it, beside a terminal of /dev/pts: the host's is the console, 5:1, in stat and
// in field 7 of /proc/self/stat, as Linux has it, so it never has the number of a terminal of /dev/pts. `a_terminal_of_the_host_is_the_console`
// in abi.rs.
#define _GNU_SOURCE
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/ioctl.h>
#include <sys/stat.h>
#include <sys/sysmacros.h>
#include <unistd.h>
// Field 7 of /proc/self/stat.
static long tty_nr(void) {
    FILE *f = fopen("/proc/self/stat", "r");
    long n = -1;
    if (f && fscanf(f, "%*d (%*[^)]) %*c %*d %*d %*d %ld", &n) != 1) n = -1;
    if (f) fclose(f);
    return n;
}
int main(void) {
    struct stat s, p;
    int m = open("/dev/ptmx", O_RDWR | O_NOCTTY), unlock = 0;
    ioctl(m, TIOCSPTLCK, &unlock);
    int t = ioctl(m, TIOCGPTPEER, O_RDWR | O_NOCTTY);
    fstat(0, &s), fstat(t, &p);
    printf("a terminal: %d, of the host: %u:%u, its tty_nr %ld, of /dev/pts: %u:%u\n", isatty(0), major(s.st_rdev), minor(s.st_rdev),
           tty_nr(), major(p.st_rdev), minor(p.st_rdev));
    return 0;
}
