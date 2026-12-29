// The state of the clock, as time keepers read it: `adjtimex` with modes 0 changes nothing and returns
// TIME_OK..TIME_ERROR. ENOSYS tells chrony and systemd-timesyncd that the kernel has no such call, which
// Linux has had since the beginning. A change is for those with CAP_SYS_TIME.
// Compared with this host's Linux by `the_state_of_the_clock_can_be_read` (abi.rs).
#define _GNU_SOURCE
#include <errno.h>
#include <stdio.h>
#include <unistd.h>
#include <string.h>
#include <sys/syscall.h>
#include <sys/time.h>
#include <time.h>
#include <sys/timex.h>
int main(void) {
    // Both sides must ask with the same rights: the guest here may be root, and the reference is not.
    if (geteuid() == 0) {
        setgid(65534);
        setuid(65534);
    }
    struct timex tx;
    memset(&tx, 0, sizeof tx);
    errno = 0;
    int r = adjtimex(&tx);
    printf("read %d %d in range %d\n", r >= 0, errno, r >= 0 && r <= TIME_ERROR);
    // A change needs CAP_SYS_TIME: refused as Linux refuses it, not as a call that is not there.
    memset(&tx, 0, sizeof tx);
    tx.modes = ADJ_OFFSET;
    tx.offset = 1;
    errno = 0;
    r = adjtimex(&tx);
    printf("change %d %d notmissing %d\n", r, errno, errno != ENOSYS);
    // Everything that is left in it is an answer. A host whose clock is kept says other numbers, but they fit together.
    struct timeval now;
    memset(&tx, 0x5a, sizeof tx);
    tx.modes = 0;
    r = adjtimex(&tx);
    gettimeofday(&now, 0);
    int lost = (tx.status & STA_UNSYNC) != 0;
    printf("synchronized %d\n", !lost);
    printf("fits %d %d\n", (r == TIME_ERROR) == lost, !lost || tx.maxerror == 16000000);
    printf("time %d tick %d precision %ld tolerance %ld rest %d\n", now.tv_sec - tx.time.tv_sec < 5 && now.tv_sec >= tx.time.tv_sec,
           tx.tick >= 9000 && tx.tick <= 11000, tx.precision, tx.tolerance, ((unsigned char *)&tx)[sizeof tx - 1]);
    int modes[] = {0x8000, 0x8001, 0xa001, 0xa000, 0x2000, 0x2001, 0xa003, 0xa002, 0xa101, 0xe001, 0xa005, 0x8003, 0xbeff, ADJ_FREQUENCY, ADJ_SETOFFSET, ADJ_TICK, ADJ_TAI};
    for (unsigned i = 0; i < sizeof modes / sizeof modes[0]; i++) {
        memset(&tx, 0, sizeof tx);
        tx.modes = modes[i];
        errno = 0;
        r = adjtimex(&tx);
        printf("modes %x: %d %d\n", modes[i], r < 0 ? r : 0, errno);
    }
    // Who only asks may have other bits set, but a frequency that can't be is refused.
    long most = 0x7fffffffffffffffL / 65536000;
    long freq[] = {most, most + 1, -most, -most - 1};
    for (int i = 0; i < 4; i++) {
        memset(&tx, 0, sizeof tx);
        tx.modes = 0xa003;
        tx.freq = freq[i];
        errno = 0;
        r = adjtimex(&tx);
        printf("frequency %d: %d %d\n", i, r < 0 ? r : 0, errno);
    }
    // A clock is not set so far ahead that it could end within 30 years.
    long far[] = {8277292035, 8277292036, 9000000000, 0x7fffffffffffffff};
    for (int i = 0; i < 4; i++) {
        struct timeval v = {far[i], 0};
        struct timespec t = {far[i], 0};
        errno = 0;
        r = syscall(SYS_settimeofday, &v, 0);
        printf("far %d: %d %d", i, r, errno);
        errno = 0;
        r = syscall(SYS_clock_settime, 0, &t);
        printf(", %d %d\n", r, errno);
    }
    memset(&tx, 0, sizeof tx);
    for (int id = -9; id < 12; id++) {
        errno = 0;
        r = clock_adjtime(id, &tx);
        printf("clock %d: %d %d\n", id, r < 0 ? r : 0, errno);
    }
    errno = 0;
    r = syscall(SYS_clock_adjtime, 99, 0);
    printf("nowhere %d %d\n", r, errno);
    errno = 0;
    r = syscall(SYS_adjtimex, 8);
    printf("nowhere %d %d\n", r, errno);
    struct timeval bad[] = {{0, 1000000}, {-1, 0}, {0, 0}};
    for (int i = 0; i < 4; i++) {
        for (int z = 0; z < 2; z++) {
            errno = 0;
            r = syscall(SYS_settimeofday, i < 3 ? &bad[i] : 0, z ? 8 : 0);
            printf("settimeofday %d %d: %d %d\n", i, z, r, errno);
        }
    }
    // Setting the clock as a whole takes that right too, and is not a call that is missing.
    struct timeval tv = {0, 0};
    errno = 0;
    r = settimeofday(&tv, 0);
    printf("settimeofday %d %d notmissing %d\n", r, errno, errno != ENOSYS);
    return 0;
}
