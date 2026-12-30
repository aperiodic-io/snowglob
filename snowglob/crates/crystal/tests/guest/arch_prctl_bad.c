#define _GNU_SOURCE
// arch_prctl with addresses that are no program's: four bases for GS and FS beyond the user half, refused with EPERM, and ARCH_GET_FS to
// an address that isn't mapped, EFAULT, as Linux 6.18 answers. The bases stay what they were. N5 of the second outside review;
// `arch_prctl_with_bad_addresses` in abi.rs.
#include <asm/prctl.h>
#include <errno.h>
#include <stdio.h>
#include <string.h>
#include <sys/syscall.h>
#include <unistd.h>
int main(void) {
    setbuf(stdout, 0);
    unsigned long vals[] = {1UL << 47, 1UL << 63, 0xffff800000000000UL, 0x00007ffffffff000UL};
    const char *names[] = {"gs", "fs"};
    int set[] = {ARCH_SET_GS, ARCH_SET_FS}, get[] = {ARCH_GET_GS, ARCH_GET_FS};
    for (int k = 0; k < 2; k++)
        for (int i = 0; i < 4; i++) {
            unsigned long old, now;
            syscall(SYS_arch_prctl, get[k], &old);
            errno = 0;
            long r = syscall(SYS_arch_prctl, set[k], vals[i]);
            int e = errno;
            syscall(SYS_arch_prctl, get[k], &now);
            if (r == 0) syscall(SYS_arch_prctl, set[k], old);
            printf("set %s %#lx: %ld %s, base %s\n", names[k], vals[i], r, r ? strerrorname_np(e) : "", now == old ? "kept" : "changed");
        }
    errno = 0;
    long r = syscall(SYS_arch_prctl, ARCH_GET_FS, (void *)8);
    printf("get fs to a bad address: %ld %s\n", r, r ? strerrorname_np(errno) : "");
    errno = 0;
    r = syscall(SYS_arch_prctl, ARCH_GET_GS, (void *)8);
    printf("get gs to a bad address: %ld %s\n", r, r ? strerrorname_np(errno) : "");
    return 0;
}
