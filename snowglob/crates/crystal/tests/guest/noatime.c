// snowglob moves no atime when a file is read; its mounts say so: noatime, in /proc/self/mountinfo and in statfs's f_flags, also for
// mounts a guest makes. Checked by `the_mounts_say_that_no_atime_moves` (abi.rs); Linux's own mounts here say relatime, so no comparison.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/mount.h>
#include <sys/stat.h>
#include <sys/statfs.h>
#include <unistd.h>
static void options(const char *point) {
    FILE *f = fopen("/proc/self/mountinfo", "r");
    char line[1024];
    while (f && fgets(line, sizeof line, f)) {
        char at[256], opts[256];
        if (sscanf(line, "%*s %*s %*s %*s %255s %255s", at, opts) == 2 && !strcmp(at, point)) {
            const char *word = "no word of atime";
            for (char *o = strtok(opts, ","); o; o = strtok(NULL, ",")) if (strstr(o, "atime")) word = o;
            printf("%s: %s\n", point, word);
        }
    }
    if (f) fclose(f);
    struct statfs s;
    if (statfs(point, &s) == 0) printf("%s: f_flags atime bits %#lx\n", point, (unsigned long)s.f_flags & 0x1c00);
}
int main(void) {
    options("/");
    mkdir("/mnt", 0755);
    mkdir("/mnt/a", 0755);
    mkdir("/mnt/b", 0755);
    printf("mount: %d\n", mount("none", "/mnt/a", "tmpfs", 0, NULL));
    options("/mnt/a");
    printf("mount strictatime: %d\n", mount("none", "/mnt/b", "tmpfs", MS_STRICTATIME, NULL));
    options("/mnt/b");
    // And so it is: a read from before the last change moves nothing.
    int fd = open("/mnt/a/f", O_CREAT | O_RDWR, 0600);
    write(fd, "x", 1);
    struct stat a, b;
    fstat(fd, &a);
    struct timespec t[2] = {{a.st_mtim.tv_sec - 100, 0}, {UTIME_OMIT, 0}};
    futimens(fd, t);
    fstat(fd, &a);
    char c;
    pread(fd, &c, 1, 0);
    fstat(fd, &b);
    printf("atime moved by read: %s\n", b.st_atime != a.st_atime ? "yes" : "no");
    return 0;
}
