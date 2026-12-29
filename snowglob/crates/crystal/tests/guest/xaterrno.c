// Names under `security.` and `trusted.` are the kernel's own: Linux refuses to set them before it looks
// at what the file system can do, so a program learns EPERM. EOPNOTSUPP would say "this file system has
// no attributes", which is another thing.
// Compared with this host's Linux by `the_kernels_own_attributes_are_refused_as_linux_does` (abi.rs).
#define _GNU_SOURCE
#include <errno.h>
#include <stdio.h>
#include <fcntl.h>
#include <string.h>
#include <sys/xattr.h>
#include <unistd.h>
int main(void) {
    // Both sides must ask with the same rights: the guest here may be root, and the reference is not.
    if (geteuid() == 0) {
        setgid(65534);
        setuid(65534);
    }
    const char *p = "/tmp/xattrerrno";
    int f = open(p, O_RDWR | O_CREAT | O_TRUNC, 0644);
    if (f < 0) { printf("no file %d\n", errno); return 0; }
    close(f);
    struct { const char *name; } names[] = {{"security.one"}, {"trusted.one"}, {"system.one"}};
    for (unsigned i = 0; i < sizeof names / sizeof names[0]; i++) {
        errno = 0;
        int r = setxattr(p, names[i].name, "v", 1, 0);
        printf("set %s %d %d\n", names[i].name, r, errno);
    }
    // Rights to the names count after the file and the name themselves, and before what can be kept.
    unsigned rev2[6] = {0x02000000}, rev3[6] = {0x03000000};
    struct { const char *path, *name; const void *v; size_t n; int flags; } more[] = {
        {"/tmp/xattr-none", "security.one", "v", 1, 0}, {"/tmp/xattr-none", "", "v", 1, 0}, {p, "", "v", 1, 0},
        {p, "security.one", "v", 1, 9}, {p, "security.one", "v", 70000, 0}, {p, "security.capability", "v", 1, 0},
        {p, "security.capability", rev2, 20, 0}, {p, "security.capability", rev2, 24, 0}, {p, "security.capability", rev3, 24, 0},
        {p, "security.", "v", 1, 0}, {p, "trusted.", "v", 1, 0}, {p, "user.", "v", 1, 0}, {p, "bogus", "v", 1, 0},
        // The value is read before the file is looked for.
        {"/tmp/xattr-none", "user.one", (void *)8, 4, 0}, {p, "user.one", (void *)8, 4, 0}, {p, "security.one", (void *)8, 4, 0},
        {p, "security.one", (void *)8, 0, 0}, {"/tmp/xattr-none", "user.one", (void *)8, 70000, 0}, {"/tmp/xattr-none", "user.one", "v", 1, 9},
    };
    for (unsigned i = 0; i < sizeof more / sizeof more[0]; i++) {
        errno = 0;
        int r = setxattr(more[i].path, more[i].name, more[i].v, more[i].n, more[i].flags);
        printf("%u: set %d %d", i, r, errno);
        errno = 0;
        r = lsetxattr(more[i].path, more[i].name, more[i].v, more[i].n, more[i].flags);
        printf(" %d %d", r, errno);
        errno = 0;
        r = removexattr(more[i].path, more[i].name);
        printf(", remove %d %d\n", r, errno);
    }
    // The same by descriptor, where one that is only a place (O_PATH) is none.
    int fds[] = {-1, open(p, O_PATH), open(p, O_RDWR)};
    for (int i = 0; i < 3; i++) {
        const char *names[] = {"", "security.one", "user.one"};
        for (int k = 0; k < 3; k++) {
            errno = 0;
            int r = k == 2 && i == 2 ? 0 : fsetxattr(fds[i], names[k], "v", 1, 0);
            printf("descriptor %d %d: set %d %d", i, k, r, errno);
            errno = 0;
            r = fsetxattr(fds[i], names[k], (void *)8, 1, 0);
            printf(" %d %d", r, errno);
            errno = 0;
            r = fgetxattr(fds[i], names[k], 0, 0);
            printf(", get %d %d", r, errno);
            errno = 0;
            r = fremovexattr(fds[i], names[k]);
            printf(", remove %d %d", r, errno);
            errno = 0;
            r = flistxattr(fds[i], 0, 0);
            printf(", list %d %d", r, errno);
            errno = 0;
            r = getxattr("/tmp/xattr-none", names[k], 0, 0);
            printf(", nowhere %d %d\n", r, errno);
        }
    }
    // Nothing is there, which is not the same as "there can't be any": Linux lists none even where none can be kept (/proc).
    errno = 0;
    int n = listxattr(p, 0, 0);
    printf("list %d %d\n", n, errno);
    unlink(p);
    return 0;
}
