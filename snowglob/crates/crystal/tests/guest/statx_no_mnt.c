// A file that lies on no mount the guest can see (a pipe, a socket, a memfd) must not be given the id of one: a program
// that compares ids would take it for a file of the root file system. Linux has ids of its own for those; we leave
// STATX_MNT_ID out. Compared with this host's Linux by `statx_gives_no_mount_id_that_is_not_the_files` (abi.rs).
#include "t.h"
#include <sys/mount.h>
#define MNT 0x1000u
struct id {
    int has;
    unsigned long v;
};
static struct id id(int d, const char *p, int flags) {
    struct statx s;
    memset(&s, 0, sizeof s);
    assert(!statx(d, p, flags, STATX_BASIC_STATS | MNT, &s));
    return (struct id){!!(s.stx_mask & MNT), ((unsigned long *)&s)[18]};
}
static void other(const char *what, int f, struct id root) {
    char p[64];
    snprintf(p, sizeof p, "/proc/self/fd/%d", f);
    struct id a = id(f, "", AT_EMPTY_PATH), b = id(AT_FDCWD, p, 0), l = id(AT_FDCWD, p, AT_SYMLINK_NOFOLLOW);
    printf("%s: not on / %d, by its link %d, the link itself on /proc %d\n", what, !a.has || a.v != root.v,
           !b.has || (b.v != root.v && b.v != l.v), l.has && l.v == id(AT_FDCWD, "/proc/self/status", 0).v);
}
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    struct id root = id(AT_FDCWD, "/", 0);
    assert(root.has);
    int p[2], s[2];
    assert(!pipe(p) && !socketpair(AF_UNIX, SOCK_STREAM, 0, s));
    int m = memfd_create("m", 0);
    assert(m >= 0);
    other("pipe", p[0], root);
    other("socket", s[0], root);
    other("memfd", m, root);
    int f = open("/proc/self/status", O_RDONLY);
    char q[64];
    snprintf(q, sizeof q, "/proc/self/fd/%d", f);
    struct id a = id(f, "", AT_EMPTY_PATH), b = id(AT_FDCWD, q, 0);
    printf("a file of /proc: has one %d, the same by its link %d, not that of / %d\n", a.has, a.v == b.v, a.v != root.v);
    return 0;
}
