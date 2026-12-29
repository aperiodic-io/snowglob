// snowglob moves no atime when a file is read; its mounts say so: noatime, in /proc/self/mountinfo and in statfs's f_flags, also for
// mounts a guest makes. Checked by `the_mounts_say_that_no_atime_moves` (abi.rs); Linux's own mounts here say relatime, so no comparison.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/mount.h>
#include <sys/stat.h>
#include <sched.h>
#include <sys/statfs.h>
#include <sys/wait.h>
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
    fflush(stdout);
    // In a namespace of its own a copy of a mount is locked, its kind of access times too, as on Linux: asking for another is EPERM,
    // asking for the same or for none is not.
    if (fork() == 0) {
        if (unshare(CLONE_NEWUSER | CLONE_NEWNS)) return printf("unshare: %s\n", strerror(errno)), 1;
        const struct { const char *name; unsigned long f; } asks[] = {
            {"relatime", MS_RELATIME}, {"strictatime", MS_STRICTATIME}, {"noatime", MS_NOATIME}, {"none", 0}};
        for (unsigned i = 0; i < sizeof asks / sizeof *asks; i++) {
            int r = mount(NULL, "/mnt/a", NULL, MS_REMOUNT | MS_BIND | asks[i].f, NULL);
            printf("locked remount %s: %s\n", asks[i].name, r ? strerror(errno) : "0");
        }
        return 0;
    }
    wait(NULL);
    return 0;
}
