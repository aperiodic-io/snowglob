// /proc/sys/fs/nr_open: root writes it on Linux. Runs as root in the machine; checked there, not against the host.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

int main(void) {
    printf("euid: %d\n", geteuid());
    int fd = open("/proc/sys/fs/nr_open", O_WRONLY);
    if (fd < 0) {
        printf("nr_open open: %s\n", strerrorname_np(errno));
        return 0;
    }
    // Read the current value first.
    int rd = open("/proc/sys/fs/nr_open", O_RDONLY);
    char old[32] = {0};
    if (rd >= 0) { read(rd, old, sizeof old - 1); close(rd); }
    printf("nr_open old: %s", old);
    // Write a lower value.
    errno = 0;
    long r = write(fd, "4096\n", 5);
    if (r < 0) {
        printf("nr_open write: %s\n", strerrorname_np(errno));
    } else {
        printf("nr_open write: ok %ld\n", r);
    }
    close(fd);
    // Read it back.
    rd = open("/proc/sys/fs/nr_open", O_RDONLY);
    if (rd >= 0) {
        char b[32] = {0};
        r = read(rd, b, sizeof b - 1);
        if (r > 0) printf("nr_open reads: %s", b);
        close(rd);
    }
    return 0;
}
