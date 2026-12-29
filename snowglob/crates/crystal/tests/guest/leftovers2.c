// Small things that gVisor's tests found snowglob to answer otherwise than Linux, without saying so.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <sched.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/sendfile.h>
#include <sys/syscall.h>
#include <sys/sysinfo.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
static int e(long r) { return r < 0 ? errno : 0; }
int main(void) {
    static char buf[8192], stack[65536] __attribute__((aligned(16)));
    // A write that goes on where the file already is, with write and not pwrite.
    {
        int fd = memfd_create("w", MFD_ALLOW_SEALING);
        ftruncate(fd, 9000);
        fcntl(fd, F_ADD_SEALS, F_SEAL_GROW);
        long r[4];
        for (int i = 0; i < 4; i++) r[i] = write(fd, buf, 3000) < 0 ? -errno : lseek(fd, 0, SEEK_CUR);
        printf("sealed, one write after another: %ld %ld %ld %ld\n", r[0], r[1], r[2], r[3]);
        close(fd);
    }
    // A file sealed against growing: a write that would leave it in the page where it ends does not happen at all.
    unsigned sizes[] = {3072, 4096, 4097, 9000}, at[] = {0, 2048, 3000, 4096, 5000, 8192, 8999, 9000};
    unsigned lens[] = {1, 1024, 2048, 4096, 8192};
    for (int s = 0; s < 4; s++) {
        printf("sealed %u:", sizes[s]);
        for (int a = 0; a < 8; a++)
            for (int l = 0; l < 5; l++) {
                int fd = memfd_create("m", MFD_ALLOW_SEALING);
                ftruncate(fd, sizes[s]);
                fcntl(fd, F_ADD_SEALS, F_SEAL_GROW);
                long r = pwrite(fd, buf, lens[l], at[a]);
                printf(" %ld", r < 0 ? -errno : r);
                close(fd);
            }
        printf("\n");
    }
    // A new stack for signals takes even where the old one cannot be told.
    stack_t s = {stack, 0, sizeof stack}, got;
    sigaltstack(&s, 0);
    s.ss_flags = SS_DISABLE;
    printf("sigaltstack bad old: %d\n", e(syscall(SYS_sigaltstack, &s, (void *)-1)));
    sigaltstack(0, &got);
    printf("after it: %d\n", got.ss_flags);
    // Positions beyond what a file can have.
    int in = memfd_create("in", 0), out = memfd_create("out", 0);
    write(in, buf, 4096);
    loff_t off = 0x7fffffffffffff00LL;
    lseek(in, 0, SEEK_SET);
    printf("sendfile far: %d\n", e(sendfile(out, in, &off, 4096)));
    int p[2];
    pipe(p);
    write(p[1], buf, 4096);
    off = 0x7fffffffffffff00LL;
    printf("splice far: %d\n", e(splice(p[0], 0, out, &off, 4096, 0)));
    // The uptime is rounded up.
    struct timespec now;
    struct sysinfo si;
    int low = 0;
    for (int i = 0; i < 20; i++) {
        clock_gettime(CLOCK_BOOTTIME, &now);
        sysinfo(&si);
        low += si.uptime < now.tv_sec + (now.tv_nsec > 0);
        usleep(1000);
    }
    printf("uptime too low: %d times\n", low);
    return 0;
}
