// fs.protected_hardlinks: what /proc/sys says, and what is done. Review 3, 28 December: our kernel refuses hard links to others' files
// (fs/src/ns.rs) but /proc/sys/fs/protected_hardlinks said 0. Linux's default, and this host's, is 1.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>
static const char *r(int x) { return x ? strerrorname_np(errno) : "yes"; }
int main(void) {
    char b[8] = {0}, d[] = "/tmp/hlXXXXXX", f[64], mine[64], l1[64], l2[64];
    int fd = open("/proc/sys/fs/protected_hardlinks", O_RDONLY);
    printf("protected_hardlinks: %s", read(fd, b, 7) > 0 ? b : "?\n");
    close(fd);
    if (!mkdtemp(d) || chmod(d, 01777)) return 1;
    snprintf(f, 64, "%s/root", d), snprintf(mine, 64, "%s/mine", d), snprintf(l1, 64, "%s/l1", d), snprintf(l2, 64, "%s/l2", d);
    close(open(f, O_CREAT | O_WRONLY, 0600));
    fflush(stdout);
    if (!fork()) {
        if (setgid(65534) || setuid(65534)) _exit(1);
        printf("nobody links root's file: %s\n", r(link(f, l1)));
        close(open(mine, O_CREAT | O_WRONLY, 0600));
        printf("nobody links its own: %s\n", r(link(mine, l2)));
        fflush(stdout);
        _exit(0);
    }
    wait(0);
    printf("root links root's file: %s\n", r(link(f, l1)));
    unlink(f), unlink(mine), unlink(l1), unlink(l2), rmdir(d);
    return 0;
}
