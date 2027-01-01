// Files with a link inside /sys/fs/cgroup and one outside it, as an image may bring them (see
// `a_linked_file_is_read_only_by_the_path_taken` in abi.rs): whether one can be written goes by the path that was taken, on the
// read-only cgroup mount or not, as on Linux. The same in the machine's first namespace and in a mount namespace of its own.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <sched.h>
#include <stdio.h>
#include <string.h>
#include <sys/statvfs.h>
#include <unistd.h>
static void look(const char *p) {
    int f = open(p, O_WRONLY);
    struct statvfs v;
    int s = statvfs(p, &v);
    printf("%s: open for writing %s, read-only %d\n", p, f < 0 ? strerrorname_np(errno) : "0", s ? -1 : !!(v.f_flag & ST_RDONLY));
    if (f >= 0) close(f);
}
static void all(void) {
    look("/etc/x");
    look("/sys/fs/cgroup/y");
    look("/sys/fs/cgroup/z");
    look("/etc/z");
    look("/etc/sz");
    look("/sys/fs/cgroup/sx");
}
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    puts("first namespace");
    all();
    if (unshare(CLONE_NEWNS)) return puts("no mount namespace"), 1;
    puts("its own");
    all();
    return 0;
}
