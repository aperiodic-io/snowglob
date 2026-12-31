// pidfd_getfd: duplicate a descriptor of another process into one's own, with Linux's permission rules
// (ptrace attach with the real ids). One line each, compared with Linux.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/syscall.h>
#include <sys/types.h>
#include <sys/wait.h>
#include <unistd.h>
static const char *er(long r) { return r < 0 ? strerrorname_np(errno) : "ok"; }
#define T(name, ...) do { printf("%s: ", name); pid_t _k = fork(); if (!_k) { alarm(5); __VA_ARGS__; _exit(0); } int _s; waitpid(_k, &_s, 0); if (WIFSIGNALED(_s)) printf("killed by %d", WTERMSIG(_s)); puts(""); } while (0)
#define E(what, x) do { errno = 0; long _r = (long)(x); printf("%s %s %ld; ", what, er(_r), _r < 0 ? -1 : _r); } while (0)
#define B(what, x) do { errno = 0; long _r = (long)(x); printf("%s %s; ", what, _r < 0 ? strerrorname_np(errno) : "ok"); } while (0)
int main(void) {
    setbuf(stdout, 0);
    char dir[] = "/tmp/pgXXXXXX";
    if (!mkdtemp(dir) || chdir(dir)) return 1;

    // A child with a file open; the parent takes the descriptor through the pidfd and reads from it.
    T("basic", int f = open("f", O_CREAT | O_TRUNC | O_RDWR, 0600); write(f, "hello", 5); lseek(f, 0, SEEK_SET);
      pid_t c = fork(); if (!c) { pause(); _exit(0); }
      int pd = syscall(SYS_pidfd_open, c, 0);
      int got = syscall(SYS_pidfd_getfd, pd, f, 0);
      E("getfd", got);
      if (got >= 0) { char b[8] = {0}; E("read copy", read(got, b, 5)); printf("byte %.5s; ", b); }
      kill(c, SIGKILL); waitpid(c, 0, 0));

    // The copy shares the open file description: one position, shared between the original and the copy.
    T("shared description", int f = open("g", O_CREAT | O_TRUNC | O_RDWR, 0600); write(f, "hello", 5); lseek(f, 2, SEEK_SET);
      pid_t c = fork(); if (!c) { pause(); _exit(0); }
      int pd = syscall(SYS_pidfd_open, c, 0);
      int got = syscall(SYS_pidfd_getfd, pd, f, 0);
      E("getfd", got);
      if (got >= 0) { char b[8] = {0}; E("read at shared pos", read(got, b, 3)); printf("got %.3s; ", b); E("pos now", lseek(f, 0, SEEK_CUR));
        B("write via copy", write(got, "XY", 2)); E("pos after", lseek(f, 0, SEEK_CUR)); }
      kill(c, SIGKILL); waitpid(c, 0, 0));

    // A child takes the parent's descriptor; same uid and dumpable, so the ptrace check passes.
    T("child from parent", int p[2]; pipe(p); pid_t c = fork();
      if (!c) { close(p[0]); int pd = syscall(SYS_pidfd_open, getppid(), 0); int got = syscall(SYS_pidfd_getfd, pd, p[1], 0);
        E("getfd", got); if (got >= 0) B("write", write(got, "y", 1)); _exit(0); }
      waitpid(c, 0, 0); close(p[1]); char b = 0; E("parent reads", read(p[0], &b, 1)); printf("byte %c; ", b));

    // After setuid to another user, the ptrace check fails: EPERM.
    T("different uid", int f = open("h", O_CREAT | O_RDWR, 0600); pid_t c = fork();
      if (!c) { if (setuid(1) == 0) { int pd = syscall(SYS_pidfd_open, getppid(), 0); B("getfd", syscall(SYS_pidfd_getfd, pd, f, 0)); } else printf("setuid %s; ", strerrorname_np(errno)); _exit(0); }
      waitpid(c, 0, 0));

    // Error cases: not a pidfd, bad target fd, flags, a process that has exited.
    T("errors", int p[2]; pipe(p);
      B("not a pidfd", syscall(SYS_pidfd_getfd, p[0], 0, 0));
      pid_t c = fork(); if (!c) { pause(); _exit(0); }
      int pd = syscall(SYS_pidfd_open, c, 0);
      B("bad target fd", syscall(SYS_pidfd_getfd, pd, 200, 0));
      B("flags nonzero", syscall(SYS_pidfd_getfd, pd, p[1], 1));
      kill(c, SIGKILL); waitpid(c, 0, 0);
      B("process gone", syscall(SYS_pidfd_getfd, pd, p[1], 0));
      B("closed pidfd", ({ close(pd); syscall(SYS_pidfd_getfd, pd, p[1], 0); })));

    // A process can take its own descriptor through its own pidfd.
    T("pidfd of self", int pd = syscall(SYS_pidfd_open, getpid(), 0); B("open self", pd);
      int p[2]; pipe(p); int got = syscall(SYS_pidfd_getfd, pd, p[1], 0); E("getfd own", got);
      if (got >= 0) { B("write own copy", write(got, "z", 1)); char b = 0; E("read original", read(p[0], &b, 1)); printf("byte %c; ", b); });

    return 0;
}
