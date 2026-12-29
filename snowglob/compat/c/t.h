/* Helpers for the C tests. Everything goes straight to fd 1 with write(2): no stdio buffer that a
 * fork could duplicate. Output must not contain addresses, pids, times or fd numbers. */
#pragma once
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <sched.h>
#include <signal.h>
#include <stdarg.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/time.h>
#include <sys/types.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#pragma GCC diagnostic ignored "-Wunused-function"
#pragma GCC diagnostic ignored "-Wunused-result"
#pragma GCC diagnostic ignored "-Wnonnull"

static void wr(int fd, const void *p, size_t n) {
    const char *c = p;
    while (n) {
        ssize_t k = write(fd, c, n);
        if (k < 0) { if (errno == EINTR) continue; _exit(99); }
        c += k; n -= k;
    }
}

__attribute__((format(printf, 1, 2))) static void out(const char *f, ...) {
    char b[8192];
    int e = errno;
    va_list a;
    va_start(a, f);
    int n = vsnprintf(b, sizeof b, f, a);
    va_end(a);
    wr(1, b, n < (int)sizeof b ? n : (int)sizeof b - 1);
    errno = e;
}

static const char *ename(int e) {
    static __thread char b[32];
    switch (e) {
#define X(n) case n: return #n;
    X(EPERM) X(ENOENT) X(ESRCH) X(EINTR) X(EIO) X(ENXIO) X(E2BIG) X(ENOEXEC) X(EBADF) X(ECHILD)
    X(EAGAIN) X(ENOMEM) X(EACCES) X(EFAULT) X(ENOTBLK) X(EBUSY) X(EEXIST) X(EXDEV) X(ENODEV)
    X(ENOTDIR) X(EISDIR) X(EINVAL) X(ENFILE) X(EMFILE) X(ENOTTY) X(ETXTBSY) X(EFBIG) X(ENOSPC)
    X(ESPIPE) X(EROFS) X(EMLINK) X(EPIPE) X(EDOM) X(ERANGE) X(EDEADLK) X(ENAMETOOLONG) X(ENOLCK)
    X(ENOSYS) X(ENOTEMPTY) X(ELOOP) X(ENOMSG) X(EIDRM) X(ENODATA) X(ETIME) X(EOVERFLOW)
    X(ENOTSOCK) X(EDESTADDRREQ) X(EMSGSIZE) X(EPROTOTYPE) X(ENOPROTOOPT) X(EPROTONOSUPPORT)
    X(ESOCKTNOSUPPORT) X(EOPNOTSUPP) X(EAFNOSUPPORT) X(EADDRINUSE) X(EADDRNOTAVAIL) X(ENETUNREACH)
    X(ECONNABORTED) X(ECONNRESET) X(ENOBUFS) X(EISCONN) X(ENOTCONN) X(ETIMEDOUT) X(ECONNREFUSED)
    X(EHOSTUNREACH) X(EALREADY) X(EINPROGRESS) X(ECANCELED) X(EOWNERDEAD) X(ENOTRECOVERABLE)
    X(EBADFD)
#undef X
    }
    snprintf(b, sizeof b, "errno %d", e);
    return b;
}

static const char *sname(int s) {
    static __thread char b[32];
    switch (s) {
#define X(n) case n: return #n;
    X(SIGHUP) X(SIGINT) X(SIGQUIT) X(SIGILL) X(SIGTRAP) X(SIGABRT) X(SIGBUS) X(SIGFPE) X(SIGKILL)
    X(SIGUSR1) X(SIGSEGV) X(SIGUSR2) X(SIGPIPE) X(SIGALRM) X(SIGTERM) X(SIGCHLD) X(SIGCONT)
    X(SIGSTOP) X(SIGTSTP) X(SIGTTIN) X(SIGTTOU) X(SIGURG) X(SIGXCPU) X(SIGXFSZ) X(SIGVTALRM)
    X(SIGPROF) X(SIGWINCH) X(SIGIO) X(SIGPWR) X(SIGSYS)
#undef X
    }
    if (s >= SIGRTMIN) snprintf(b, sizeof b, "SIGRTMIN+%d", s - SIGRTMIN);
    else snprintf(b, sizeof b, "signal %d", s);
    return b;
}

/* R: print the exact result. E: any non-negative result is "ok" (use for fds, pids, addresses).
 * OK: print whether a condition holds. All print the errno name on -1. */
static void res_(const char *s, long r, int exact) {
    if (r == -1) out("%s = -1 %s\n", s, ename(errno));
    else if (exact) out("%s = %ld\n", s, r);
    else out("%s = ok\n", s);
}
#define R(x) ({ errno = 0; long r_ = (long)(x); res_(#x, r_, 1); r_; })
#define E(x) ({ errno = 0; long r_ = (long)(x); res_(#x, r_, 0); r_; })
#define OK(x) ({ int r_ = !!(x); out("%s: %s\n", #x, r_ ? "yes" : "NO"); r_; })
/* PT: for pthread-style functions that return an errno value. */
#define PT(x) ({ int r_ = (x); out("%s = %s\n", #x, r_ ? ename(r_) : "0"); r_; })
/* MUST: setup that is not itself under test. */
#define MUST(x) ({ long m_ = (long)(x); if (m_ == -1) { out("setup: %s: %s\n", #x, ename(errno)); _exit(98); } m_; })

static void wstat(const char *who, int st) {
    if (WIFEXITED(st)) out("%s: exit %d\n", who, WEXITSTATUS(st));
    else if (WIFSIGNALED(st)) out("%s: killed by %s\n", who, sname(WTERMSIG(st)));
    else if (WIFSTOPPED(st)) out("%s: stopped by %s\n", who, sname(WSTOPSIG(st)));
    else if (WIFCONTINUED(st)) out("%s: continued\n", who);
    else out("%s: status %x\n", who, st);
}

static void reap(const char *who, pid_t p) {
    int st;
    while (waitpid(p, &st, 0) < 0)
        if (errno != EINTR) { out("%s: waitpid %s\n", who, ename(errno)); return; }
    wstat(who, st);
}

static long long now_ms(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * 1000LL + t.tv_nsec / 1000000;
}

static void ms(int n) {
    struct timespec t = {n / 1000, n % 1000 * 1000000L};
    while (nanosleep(&t, &t) < 0 && errno == EINTR) {}
}

/* A pipe used as a one-shot barrier between processes: one post() per await(). */
typedef struct { int fd[2]; } gate;
static gate gate_new(void) { gate g; MUST(pipe(g.fd)); return g; }
static void post(gate g) { wr(g.fd[1], "x", 1); }
static void await(gate g) { char c; while (read(g.fd[0], &c, 1) < 0 && errno == EINTR) {} }

static void put(const char *path, const char *s) {
    int fd = MUST(open(path, O_WRONLY | O_CREAT | O_TRUNC, 0644));
    wr(fd, s, strlen(s));
    close(fd);
}

static void show(const char *path) {
    char b[4096];
    int fd = open(path, O_RDONLY);
    if (fd < 0) { out("%s: %s\n", path, ename(errno)); return; }
    ssize_t n = read(fd, b, sizeof b - 1);
    close(fd);
    b[n < 0 ? 0 : n] = 0;
    out("%s: \"%s\"\n", path, b);
}
