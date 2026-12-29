// floors.c: what the mechanisms of a stop cost on this host by themselves, without snowglob: `cc -O2 -o floors bench/floors.c &&
// ./floors`, and `taskset -c 0 ./floors` for everything on one CPU. docs/perf/stops.md compares them with a stop of a machine.
//
// A bare system call; one that seccomp turns into SIGSYS, with a handler that answers it; one that seccomp hands to another
// process as a user notification, which lets it go on (as the engine hands a stop to the kernel); the same from inside a SIGSYS
// handler, the whole chain of a stop; a fault on a write-protected page whose handler unprotects it; and handing control to
// another process and back over shared memory, by futex.
#define _GNU_SOURCE
#include <linux/filter.h>
#include <linux/futex.h>
#include <linux/seccomp.h>
#include <signal.h>
#include <stdatomic.h>
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/prctl.h>
#include <sys/socket.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

static double now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * 1e6 + t.tv_nsec / 1e3;
}
static long psz;
static void on_segv(int s, siginfo_t *i, void *c) {
    (void)s, (void)c;
    mprotect((void *)((long)i->si_addr & ~(psz - 1)), psz, PROT_READ | PROT_WRITE);
}
// getppid traps; from the handler getpgrp goes to the supervisor; getpid is answered by the handler alone.
static void on_sys(int s, siginfo_t *i, void *c) {
    (void)s;
    if (i->si_syscall == SYS_getppid)
        syscall(SYS_getpgrp);
    ((ucontext_t *)c)->uc_mcontext.gregs[REG_RAX] = 0;
}
static long fx(atomic_int *a, int op, int v) { return syscall(SYS_futex, a, op, v, NULL, NULL, 0); }
static int must(int ok, const char *what) {
    if (!ok) {
        perror(what);
        exit(1);
    }
    return ok;
}

int main(void) {
    int n = 100000;
    double t;
    psz = sysconf(_SC_PAGESIZE);
    t = now();
    for (int i = 0; i < n; i++)
        syscall(SYS_getpid);
    printf("bare system call                         %7.3f us\n", (now() - t) / n);

    atomic_int *sh = mmap(NULL, 4096, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
    must(sh != MAP_FAILED, "mmap");
    // Whatever is buffered would be written by both.
    fflush(stdout);
    pid_t c = fork();
    if (c == 0) {
        for (int i = 0; i < n / 10; i++) {
            while (atomic_load(sh) != 1)
                fx(sh, FUTEX_WAIT, 0);
            atomic_store(sh, 0);
            fx(sh, FUTEX_WAKE, 1);
        }
        _exit(0);
    }
    t = now();
    for (int i = 0; i < n / 10; i++) {
        atomic_store(sh, 1);
        fx(sh, FUTEX_WAKE, 1);
        while (atomic_load(sh) != 0)
            fx(sh, FUTEX_WAIT, 1);
    }
    printf("to another process and back, by futex    %7.3f us\n", (now() - t) / (n / 10));
    waitpid(c, NULL, 0);

    struct sigaction a = {0};
    a.sa_sigaction = on_segv;
    a.sa_flags = SA_SIGINFO;
    sigaction(SIGSEGV, &a, NULL);
    char *page = mmap(NULL, psz, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    must(page != MAP_FAILED, "mmap");
    page[0] = 1;
    t = now();
    for (int i = 0; i < n / 10; i++) {
        mprotect(page, psz, PROT_READ);
        page[0] = i;
    }
    printf("fault on a protected page, and handler   %7.3f us\n", (now() - t) / (n / 10));

    int sv[2];
    must(socketpair(AF_UNIX, SOCK_STREAM, 0, sv) == 0, "socketpair");
    fflush(stdout);
    c = fork();
    if (c == 0) {
        a.sa_sigaction = on_sys;
        sigaction(SIGSYS, &a, NULL);
        struct sock_filter f[] = {
            BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(struct seccomp_data, nr)),
            BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_getppid, 0, 1),
            BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_TRAP),
            BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_getpid, 0, 1),
            BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_TRAP),
            BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_getpgrp, 0, 1),
            BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_USER_NOTIF),
            BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ALLOW),
        };
        struct sock_fprog p = {sizeof f / sizeof f[0], f};
        prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0);
        int l = syscall(SYS_seccomp, SECCOMP_SET_MODE_FILTER, SECCOMP_FILTER_FLAG_NEW_LISTENER, &p);
        must(l >= 0 && write(sv[1], &l, 4) == 4, "listener");
        double r[3];
        long nr[3] = {SYS_getpid, SYS_getpgrp, SYS_getppid};
        for (int k = 0; k < 3; k++) {
            t = now();
            for (int i = 0; i < n; i++)
                syscall(nr[k]);
            r[k] = (now() - t) / n;
        }
        printf("trapped to SIGSYS, answered by handler   %7.3f us\n", r[0]);
        printf("user notification, let go on            %7.3f us\n", r[1]);
        printf("trap, then a notification from handler  %7.3f us\n", r[2]);
        fflush(stdout);
        _exit(0);
    }
    int l;
    must(read(sv[0], &l, 4) == 4, "read");
    int fd = syscall(SYS_pidfd_getfd, (int)syscall(SYS_pidfd_open, c, 0), l, 0);
    must(fd >= 0, "pidfd_getfd");
    struct seccomp_notif q;
    struct seccomp_notif_resp rs;
    for (int i = 0; i < 2 * n; i++) {
        memset(&q, 0, sizeof q);
        must(ioctl(fd, SECCOMP_IOCTL_NOTIF_RECV, &q) == 0, "recv");
        memset(&rs, 0, sizeof rs);
        rs.id = q.id;
        rs.flags = SECCOMP_USER_NOTIF_FLAG_CONTINUE;
        must(ioctl(fd, SECCOMP_IOCTL_NOTIF_SEND, &rs) == 0, "send");
    }
    waitpid(c, NULL, 0);
    return 0;
}
