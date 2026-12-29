// Process and descriptor edges that supervisors, runners and sandboxes of their own use: pidfd, close_range, execveat of
// an anonymous file, the parent's death, NOFILE, half-closed sockets, ppoll and select. One line each, compared with Linux.
// clone3 isn't here: ours declines it on purpose (ENOSYS), and the C libraries go on with clone.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <linux/sched.h>
#include <poll.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/mman.h>
#include <sys/prctl.h>
#include <sys/resource.h>
#include <sys/select.h>
#include <sys/socket.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>
static const char *er(long r) { return r < 0 ? strerrorname_np(errno) : "ok"; }
#define T(name, ...) do { printf("%s: ", name); pid_t _k = fork(); if (!_k) { alarm(5); __VA_ARGS__; _exit(0); } int _s; waitpid(_k, &_s, 0); if (WIFSIGNALED(_s)) printf("killed by %d", WTERMSIG(_s)); puts(""); } while (0)
#define E(what, x) do { errno = 0; long _r = (long)(x); printf("%s %s %ld; ", what, er(_r), _r < 0 ? -1 : _r); } while (0)
#define B(what, x) do { errno = 0; long _r = (long)(x); printf("%s %s; ", what, _r < 0 ? strerrorname_np(errno) : "ok"); } while (0)
static void noop(int s) { (void)s; }
// Our own program into `to`.
static void copy(int to) {
    int me = open("/proc/self/exe", O_RDONLY);
    char b[65536];
    long n;
    while ((n = read(me, b, sizeof b)) > 0) write(to, b, n);
    close(me);
}
int main(int argc, char **argv) {
    setbuf(stdout, 0);
    if (argc > 1 && !strcmp(argv[1], "hello")) { printf("hello from %s; ", argv[0]); return 3; }
    if (argc > 1 && !strcmp(argv[1], "hold")) { sleep(3); return 0; }
    char dir[] = "/tmp/pcXXXXXX";
    if (!mkdtemp(dir) || chdir(dir)) return 1;
    T("pidfd", pid_t c = fork(); if (!c) { pause(); _exit(0); } int p = syscall(SYS_pidfd_open, c, 0); B("open", p); struct pollfd f = {p, POLLIN};
      E("poll alive", poll(&f, 1, 0)); B("send", syscall(SYS_pidfd_send_signal, p, SIGTERM, 0, 0)); E("poll dead", poll(&f, 1, 1000)); printf("revents %x; ", f.revents);
      siginfo_t i = {0}; B("waitid P_PIDFD", waitid(P_PIDFD, p, &i, WEXITED)); printf("status %d code %d; ", i.si_status, i.si_code); B("send to reaped", syscall(SYS_pidfd_send_signal, p, SIGTERM, 0, 0));
      B("open of nobody", syscall(SYS_pidfd_open, 999999, 0)); B("bad flags", syscall(SYS_pidfd_open, getpid(), 1)));
    T("close_range", for (int i = 0; i < 5; i++) dup2(0, 10 + i); B("close 11..12", syscall(SYS_close_range, 11, 12, 0)); E("10", fcntl(10, F_GETFD) >= 0); E("11", fcntl(11, F_GETFD) >= 0);
      E("13", fcntl(13, F_GETFD) >= 0); B("cloexec", syscall(SYS_close_range, 13, ~0U, 4)); E("13 flags", fcntl(13, F_GETFD)); B("reversed", syscall(SYS_close_range, 5, 4, 0));
      B("bad flags", syscall(SYS_close_range, 20, 30, 1 << 10)));
    // A file open for writing can't be run (ETXTBSY), but the descriptor that memfd_create gave doesn't count as one: runtimes
    // write a program into a memfd and run it. A memfd opened again through /proc does count.
    T("execveat of a memfd", int m = memfd_create("prog", MFD_CLOEXEC); copy(m);
      pid_t c = fork(); if (!c) { syscall(SYS_execveat, m, "", (char *[]){"from-memfd", "hello", 0}, (char *[]){0}, AT_EMPTY_PATH); printf("exec %s; ", strerrorname_np(errno)); _exit(9); }
      int s; waitpid(c, &s, 0); printf("exit %d; ", WEXITSTATUS(s)); B("without AT_EMPTY_PATH", syscall(SYS_execveat, m, "", (char *[]){"x", 0}, (char *[]){0}, 0));
      printf("F_GETFL %o; ", fcntl(m, F_GETFL)); char q[64], t[256] = {0}; snprintf(q, 64, "/proc/self/fdinfo/%d", m); int i = open(q, O_RDONLY); read(i, t, 255);
      char *fl = strstr(t, "flags:"); printf("fdinfo %.*s; ", fl ? (int)strcspn(fl, "\n") : 1, fl ? fl : "?"));
    T("memfd opened again for writing", int m = memfd_create("prog", 0); copy(m); char q[64]; snprintf(q, 64, "/proc/self/fd/%d", m); B("reopen", open(q, O_RDWR));
      pid_t c = fork(); if (!c) { syscall(SYS_execveat, m, "", (char *[]){"x", "hello", 0}, (char *[]){0}, AT_EMPTY_PATH); printf("exec %s; ", strerrorname_np(errno)); _exit(9); }
      int s; waitpid(c, &s, 0); printf("exit %d; ", WEXITSTATUS(s)));
    T("a running memfd", int m = memfd_create("prog", 0); copy(m); pid_t c = fork(); if (!c) { syscall(SYS_execveat, m, "", (char *[]){"x", "hold", 0}, (char *[]){0}, AT_EMPTY_PATH); _exit(9); }
      usleep(200000); char q[64]; snprintf(q, 64, "/proc/self/fd/%d", m); B("reopen for writing", open(q, O_RDWR)); B("write through its own", pwrite(m, "\x7f", 1, 0)); kill(c, SIGKILL); waitpid(c, 0, 0));
    T("a file open for writing", int f = open("prog", O_CREAT | O_TRUNC | O_RDWR, 0755); copy(f); pid_t c = fork(); if (!c) { execl("prog", "x", "hello", (char *)0); printf("exec %s; ", strerrorname_np(errno)); _exit(9); }
      int s; waitpid(c, &s, 0); printf("exit %d; ", WEXITSTATUS(s)); close(f); c = fork(); if (!c) { execl("prog", "x", "hello", (char *)0); _exit(9); } waitpid(c, &s, 0); printf("closed, exit %d; ", WEXITSTATUS(s)));
    T("parent death signal", int p[2]; pipe(p); pid_t mid = fork(); if (!mid) { pid_t c = fork(); if (!c) { prctl(PR_SET_PDEATHSIG, SIGUSR1); signal(SIGUSR1, SIG_DFL);
      write(p[1], "r", 1); pause(); _exit(0); } char r; read(p[0], &r, 1); _exit(0); } waitpid(mid, 0, 0); usleep(100000); int v = -1; B("get", prctl(PR_GET_PDEATHSIG, &v)); printf("own %d; ", v);
      B("bad signal", prctl(PR_SET_PDEATHSIG, 99)));
    T("NOFILE", struct rlimit l = {8, 8}; B("set", setrlimit(RLIMIT_NOFILE, &l)); B("dup2 to 8", dup2(0, 8)); B("dup2 to 7", dup2(0, 7)); B("F_DUPFD 7", fcntl(0, F_DUPFD, 7));
      int k = 0; while (dup(0) >= 0) k++; printf("more %d; ", k); B("then", dup(0)); B("pipe", ({ int p[2]; pipe(p); })););
    T("half-closed sockets", int s[2]; socketpair(AF_UNIX, SOCK_STREAM, 0, s); int e = epoll_create1(0); struct epoll_event v = {EPOLLIN | EPOLLRDHUP, {0}}; epoll_ctl(e, EPOLL_CTL_ADD, s[0], &v);
      B("shutdown wr", shutdown(s[1], SHUT_WR)); struct epoll_event o = {0}; E("wait", epoll_wait(e, &o, 1, 0)); printf("events %x; ", o.events); E("read", read(s[0], &(char){0}, 1));
      E("write back", write(s[0], "x", 1)); E("peer reads", read(s[1], &(char){0}, 1)); B("shutdown bad how", shutdown(s[0], 7)); B("shutdown a pipe", ({ int p[2]; pipe(p); shutdown(p[0], 0); })));
    T("ppoll with a mask", sigset_t m, o; sigemptyset(&m); sigaddset(&m, SIGUSR1); sigprocmask(SIG_BLOCK, &m, &o); signal(SIGUSR1, SIG_IGN); struct sigaction a = {0}; a.sa_handler = (void (*)(int))1;
      kill(getpid(), SIGUSR1); struct timespec t = {0, 50000000}; E("ppoll unblocking", ppoll(0, 0, &t, &o)); sigset_t p; sigpending(&p); printf("still pending %d; ", sigismember(&p, SIGUSR1)));
    T("ppoll wakes for a handler", sigset_t m, o; sigemptyset(&m); sigaddset(&m, SIGUSR1); sigprocmask(SIG_BLOCK, &m, &o); struct sigaction h = {0}; h.sa_handler = (void (*)(int))noop; sigaction(SIGUSR1, &h, 0);
      kill(getpid(), SIGUSR1); struct timespec t = {1, 0}; E("ppoll", ppoll(0, 0, &t, &o)));
    T("select", int p[2]; pipe(p); fd_set r, w; FD_ZERO(&r); FD_ZERO(&w); FD_SET(p[0], &r); FD_SET(p[1], &w); struct timeval t = {0, 0}; E("n", select(p[1] + 1, &r, &w, 0, &t));
      printf("r %d w %d; ", FD_ISSET(p[0], &r), FD_ISSET(p[1], &w)); FD_ZERO(&r); FD_SET(50, &r); t.tv_usec = 0; E("closed fd", select(51, &r, 0, 0, &t)); E("negative n", select(-1, 0, 0, 0, &t));
      t.tv_usec = 2000000; E("bad timeout", select(0, 0, 0, 0, &t)));
    return 0;
}
