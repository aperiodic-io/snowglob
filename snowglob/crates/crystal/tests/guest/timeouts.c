// How long to wait, as an address nobody has and as numbers at and over the edge. Our kernel once marked the kind of a time limit with
// the two highest bits of its address, and a program that set them itself was answered as if it had asked for something else.
#include "t.h"
#include <linux/futex.h>
#include <sys/sem.h>
static char *kind[] = {"bit 63", "bit 62", "both", "bit 63 and a good one", "bit 62 and a good one", "bit 62 and a time of day", "bit 63 and 5"};
static struct timespec zero;
static struct timeval day = {0, 5000};
static unsigned long bad(int i) {
    unsigned long hi = 1ul << 63, lo = 1ul << 62;
    unsigned long v[] = {hi, lo, hi | lo, hi | (unsigned long)&zero, lo | (unsigned long)&zero, lo | (unsigned long)&day, hi | 5};
    return v[i];
}
static void say(const char *what, long r) { printf("  %s = %ld %s\n", what, r, r == -1 ? strerrorname_np(errno) : ""); }
#define S(what, ...) (errno = 0, say(what, syscall(__VA_ARGS__)))
static long usec(long s, long us, int with) {
    struct timeval t = {s, us};
    long r = syscall(SYS_select, 0, 0, 0, 0, &t);
    printf("  select %ld %ld = %ld %s", s, us, r, r == -1 ? strerrorname_np(errno) : "");
    printf(with ? ", left %ld %ld\n" : "\n", (long)t.tv_sec, (long)t.tv_usec);
}
int main(void) {
    int p[2], u[2], f = 0, sem = semget(IPC_PRIVATE, 1, 0600);
    pipe(p);
    socketpair(AF_UNIX, SOCK_DGRAM, 0, u);
    int ep = epoll_create1(0);
    unsigned long set = 1ul << (SIGUSR1 - 1);
    sigset_t s;
    sigemptyset(&s);
    sigaddset(&s, SIGUSR1);
    sigprocmask(SIG_BLOCK, &s, 0);
    for (int i = 0; i < 7; i++) {
        unsigned long t = bad(i);
        struct pollfd pf = {p[0], POLLIN};
        struct epoll_event ev;
        struct sembuf sb = {0, -1, 0};
        char b[8];
        struct iovec io = {b, 8};
        struct mmsghdr m = {{0, 0, &io, 1}};
        printf("%s\n", kind[i]);
        S("nanosleep", SYS_nanosleep, t, 0);
        S("clock_nanosleep", SYS_clock_nanosleep, 1, 0, t, 0);
        S("clock_nanosleep until", SYS_clock_nanosleep, 1, 1, t, 0);
        S("futex wait", SYS_futex, &f, FUTEX_WAIT, 0, t, 0, 0);
        S("futex wait, other number", SYS_futex, &f, FUTEX_WAIT, 1, t, 0, 0);
        S("futex wait until", SYS_futex, &f, FUTEX_WAIT_BITSET, 0, t, 0, -1);
        S("ppoll", SYS_ppoll, &pf, 1, t, 0, 8);
        S("pselect6", SYS_pselect6, 0, 0, 0, 0, t, 0);
        S("select", SYS_select, 0, 0, 0, 0, t);
        S("rt_sigtimedwait", SYS_rt_sigtimedwait, &set, 0, t, 8);
        S("semtimedop", SYS_semtimedop, sem, &sb, 1, t);
        S("recvmmsg", SYS_recvmmsg, u[0], &m, 1, 0, t);
        S("epoll_pwait2", SYS_epoll_pwait2, ep, &ev, 1, t, 0, 8);
        S("setitimer", SYS_setitimer, 0, t, 0);
        S("utimes", SYS_utimes, "/nothing", t);
    }
    // Only `select` takes more microseconds than a second has.
    printf("microseconds\n");
    usec(0, 0, 1), usec(0, 999, 0), usec(0, 1000000, 0), usec(0, 1000001, 0), usec(1, -1, 1), usec(1, -999999, 1), usec(1, -1000000, 0), usec(0, -1000000, 1);
    usec(-1, 0, 1), usec(-1, 999999, 1), usec(-1, 1000000, 0), usec(-2, 1000000, 1), usec(1L << 63, 0, 1), usec(-1ul >> 1, 1000000, 1), usec(0, 1L << 63, 1);
    int fd = open("/tmp/timeouts", O_CREAT | O_RDWR, 0600);
    if (fd < 0) mkdir("/tmp", 0777), fd = open("/tmp/timeouts", O_CREAT | O_RDWR, 0600);
    long us[] = {0, 999999, 1000000, -1, -1000000, 1L << 62};
    for (int i = 0; i < 6; i++)
        for (int second = 0; second < 2; second++) {
            struct timeval t[2] = {{7, 5}, {7, 5}};
            struct stat st;
            t[second].tv_usec = us[i];
            printf(" %ld in the %s\n", us[i], second ? "second" : "first");
            S("utimes", SYS_utimes, "/tmp/timeouts", t);
            fstat(fd, &st);
            printf("  %ld.%09ld %ld.%09ld\n", st.st_atim.tv_sec, st.st_atim.tv_nsec, st.st_mtim.tv_sec, st.st_mtim.tv_nsec);
            S("utimes of nothing", SYS_utimes, "/tmp/nothing", t);
            S("futimesat", SYS_futimesat, AT_FDCWD, "/tmp/timeouts", t);
            if (us[i]) S("setitimer", SYS_setitimer, 0, t, 0);
            S("SO_RCVTIMEO", SYS_setsockopt, u[0], SOL_SOCKET, SO_RCVTIMEO, &t[second], 16);
        }
    struct itimerval off = {0};
    setitimer(0, &off, 0);
    // What is left over is written back where it was read, and by `poll` nowhere.
    struct timeval tv = {4, 1000000};
    struct timespec ts = {5, 0};
    fd_set r;
    FD_ZERO(&r);
    FD_SET(p[0], &r);
    write(p[1], "x", 1);
    S("select", SYS_select, p[0] + 1, &r, 0, 0, &tv);
    printf("  %d\n", tv.tv_sec == 4 && tv.tv_usec < 1000000 || tv.tv_sec == 5 && tv.tv_usec == 0);
    S("pselect6", SYS_pselect6, p[0] + 1, &r, 0, 0, &ts, 0);
    printf("  %d\n", ts.tv_sec == 4 && ts.tv_nsec < 1000000000 || ts.tv_sec == 5 && ts.tv_nsec == 0);
    struct pollfd pf = {p[1], POLLIN};
    S("poll", SYS_poll, &pf, 1, 3);
    S("poll", SYS_poll, &pf, 1, 0);
    pf.fd = p[0];
    S("poll", SYS_poll, &pf, 1, -1);
    S("poll", SYS_poll, &pf, 1, 0x80000000u);
    unlink("/tmp/timeouts");
    semctl(sem, 0, IPC_RMID);
    return 0;
}
