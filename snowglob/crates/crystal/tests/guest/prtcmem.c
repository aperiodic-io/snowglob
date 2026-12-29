// `prctl(PR_SET_MM)` changes the memory map of a process, and only one with CAP_SYS_RESOURCE may: Linux
// answers EPERM to everyone else. EINVAL says "no such option", which a program may try another way.
// Compared with this host's Linux by `set_mm_is_refused_as_linux_refuses_it` (abi.rs).
#define _GNU_SOURCE
#include <errno.h>
#include <stdio.h>
#include <unistd.h>
#include <sys/prctl.h>
#define SET_MM 35
int main(void) {
    // Both sides must ask with the same rights: the guest here may be root, and the reference is not.
    if (geteuid() == 0) {
        setgid(65534);
        setuid(65534);
    }
    errno = 0;
    long r = prctl(SET_MM, 0, 0, 0, 0);
    printf("set mm %ld %d\n", r, errno);
    // 15 asks for the size of a structure, which we don't have.
    for (int o = 1; o < 15; o++) {
        errno = 0;
        r = prctl(SET_MM, o, 0x1000, 0, 0);
        printf("set mm %d: %ld %d", o, r, errno);
        errno = 0;
        r = prctl(SET_MM, o, 0x1000, 1, 0);
        printf(", more %ld %d", r, errno);
        errno = 0;
        r = prctl(SET_MM, o, 0x1000, 0, 1);
        printf(", too much %ld %d\n", r, errno);
    }
    return 0;
}
