// /proc/sys/fs/nr_open, as root in the machine; checked there, not against the host, whose setting is not touched.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/resource.h>
#include <unistd.h>

static void show(void) {
    char b[32] = {0};
    int f = open("/proc/sys/fs/nr_open", O_RDONLY);
    if (read(f, b, sizeof b - 1) > 0) printf("nr_open reads: %s", b);
    close(f);
}

static void put(const char *s) {
    int f = open("/proc/sys/fs/nr_open", O_WRONLY);
    errno = 0;
    long r = write(f, s, strlen(s));
    printf("write %s: %s\n", s, r < 0 ? strerrorname_np(errno) : "ok");
    close(f);
}

static void limit(rlim_t soft, rlim_t hard) {
    struct rlimit r = {soft, hard};
    printf("setrlimit %lu %lu: %s\n", (unsigned long)soft, (unsigned long)hard,
           setrlimit(RLIMIT_NOFILE, &r) ? strerrorname_np(errno) : "ok");
}

int main(void) {
    show();
    put("63");
    put("65537");
    put("100000");
    put("64");
    put("65536");
    put("4096");
    show();
    limit(100, 8192);
    limit(100, 4097);
    limit(4096, 4096);
    fflush(stdout);
    char c;
    if (read(0, &c, 1) != 1) return 1;
    show();
    limit(100, 4097);
}
