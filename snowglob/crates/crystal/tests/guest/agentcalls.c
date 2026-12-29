// The calls that agents, shells and test runners make most, in their corners: files, processes, signals, poll and epoll,
// clone and exec. One line each, compared with Linux. SEEK_DATA and SEEK_HOLE are not here: what they find depends on the
// file system, and ours, like many of Linux's, has no holes to tell.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/file.h>
#include <sys/resource.h>
#include <sys/signalfd.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>
extern char **environ;
static const char *er(long r) { return r < 0 ? strerrorname_np(errno) : "ok"; }
#define T(name, ...) do { printf("%s: ", name); pid_t _k = fork(); if (!_k) { alarm(5); __VA_ARGS__; _exit(0); } int _s; waitpid(_k, &_s, 0); if (WIFSIGNALED(_s)) printf("killed by %d", WTERMSIG(_s)); puts(""); } while (0)
#define E(what, x) do { errno = 0; long _r = (long)(x); printf("%s %s %ld; ", what, er(_r), _r < 0 ? -1 : _r); } while (0)
static volatile int got;
static void on(int s) { got = s; }
int main(int argc, char **argv) {
    setbuf(stdout, 0);
    // After an exec: which of the two descriptors are still open.
    if (argc == 4 && !strcmp(argv[1], "fds")) {
        for (int i = 2; i < 4; i++) printf("%s ", fcntl(atoi(argv[i]), F_GETFD) < 0 ? "closed" : "open");
        return 0;
    }
    char dir[] = "/tmp/acXXXXXX";
    if (!mkdtemp(dir) || chdir(dir)) return 1;
    // Files.
    T("append and pwrite", int f = open("a", O_CREAT | O_TRUNC | O_RDWR | O_APPEND, 0644); write(f, "abc", 3); E("pwrite at 0", pwrite(f, "X", 1, 0));
      char b[8] = {0}; pread(f, b, 8, 0); printf("now %s; ", b); E("lseek", lseek(f, 0, SEEK_CUR)));
    T("truncate while open", int f = open("t", O_CREAT | O_TRUNC | O_RDWR, 0644); write(f, "hello", 5); E("ftruncate 2", ftruncate(f, 2));
      E("pos", lseek(f, 0, SEEK_CUR)); E("write", write(f, "!", 1)); struct stat st; fstat(f, &st); printf("size %ld; ", (long)st.st_size));
    T("rename over open file", int f = open("r1", O_CREAT | O_TRUNC | O_RDWR, 0644); write(f, "old", 3); int g = open("r2", O_CREAT | O_TRUNC | O_RDWR, 0644);
      write(g, "new", 3); E("rename", rename("r2", "r1")); char b[4] = {0}; pread(f, b, 3, 0); printf("old fd reads %s; ", b);
      struct stat st; fstat(f, &st); printf("links %ld; ", (long)st.st_nlink));
    T("unlink open, then fstat", int f = open("u", O_CREAT | O_TRUNC | O_RDWR, 0644); E("unlink", unlink("u")); struct stat st; fstat(f, &st);
      printf("links %ld; ", (long)st.st_nlink); E("write", write(f, "x", 1)); E("open again", open("u", O_RDONLY)));
    T("rename edge cases", mkdir("d1", 0755); mkdir("d2", 0755); close(open("d2/x", O_CREAT, 0644)); E("dir over full dir", rename("d1", "d2"));
      E("dir into itself", rename("d1", "d1/sub")); close(open("f", O_CREAT, 0644)); E("file over dir", rename("f", "d1")); E("dir over file", rename("d1", "f"));
      E("same", rename("f", "f")));
    T("O_EXCL and links", E("excl", open("e", O_CREAT | O_EXCL | O_WRONLY, 0644)); E("excl again", open("e", O_CREAT | O_EXCL | O_WRONLY, 0644));
      symlink("e", "s"); E("excl on symlink", open("s", O_CREAT | O_EXCL | O_WRONLY, 0644)); E("nofollow", open("s", O_RDONLY | O_NOFOLLOW));
      E("dangling creat", (symlink("nothere", "s2"), open("s2", O_CREAT | O_WRONLY, 0644))); E("now there", access("nothere", F_OK)));
    T("directory opens", E("write a dir", open(".", O_WRONLY)); E("O_DIRECTORY file", open("e", O_RDONLY | O_DIRECTORY)); E("trailing slash", open("e/", O_RDONLY));
      E("creat trailing slash", open("new/", O_CREAT | O_WRONLY, 0644)); E("rmdir .", rmdir(".")); E("rmdir full", rmdir("d2")); E("unlink dir", unlink("d1")));
    T("flock and fcntl locks", int f = open("l", O_CREAT | O_RDWR, 0644); int g = open("l", O_RDWR); E("flock ex", flock(f, LOCK_EX | LOCK_NB));
      E("second ex", flock(g, LOCK_EX | LOCK_NB)); E("dup shares", flock(dup(f), LOCK_EX | LOCK_NB)); struct flock k = {F_WRLCK, SEEK_SET, 0, 10, 0};
      E("posix wr", fcntl(f, F_SETLK, &k)); pid_t c = fork(); if (!c) { struct flock q = {F_WRLCK, SEEK_SET, 5, 10, 0}; printf("child %s; ", er(fcntl(g, F_SETLK, &q)));
      fcntl(g, F_GETLK, &q); printf("blocker type %d start %ld len %ld; ", q.l_type, (long)q.l_start, (long)q.l_len); _exit(0); } waitpid(c, 0, 0));
    T("dup3 and cloexec", int f = open("e", O_RDONLY); E("dup3 same", dup3(f, f, 0)); E("dup3 bad flag", dup3(f, 9, 1)); E("dup3 cloexec", dup3(f, 9, O_CLOEXEC));
      E("flags", fcntl(9, F_GETFD)); E("F_DUPFD_CLOEXEC", fcntl(f, F_DUPFD_CLOEXEC, 20)); E("flags", fcntl(20, F_GETFD)));
    T("pipes", int p[2]; pipe(p); close(p[0]); signal(SIGPIPE, SIG_IGN); E("write to no reader", write(p[1], "x", 1)); int q[2]; pipe2(q, O_NONBLOCK);
      E("read empty", read(q[0], &(char){0}, 1)); close(q[1]); E("read closed", read(q[0], &(char){0}, 1)); E("size", fcntl(p[1], F_GETPIPE_SZ)));
    // Processes.
    T("waitid", pid_t c = fork(); if (!c) _exit(7); siginfo_t i = {0}; E("WNOWAIT", waitid(P_PID, c, &i, WEXITED | WNOWAIT)); printf("status %d code %d; ", i.si_status, i.si_code);
      E("again", waitid(P_PID, c, &i, WEXITED)); E("gone", waitid(P_PID, c, &i, WEXITED)); E("none", waitpid(-1, 0, WNOHANG)));
    // The child waits after it goes on, so that its continuing is told and not its end.
    T("wait for stopped", pid_t c = fork(); if (!c) { raise(SIGSTOP); for (;;) pause(); } int s; E("WUNTRACED is it", waitpid(c, &s, WUNTRACED) == c); printf("stopped %d sig %d; ", WIFSTOPPED(s), WSTOPSIG(s));
      kill(c, SIGCONT); E("WCONTINUED is it", waitpid(c, &s, WCONTINUED) == c); printf("continued %d; ", WIFCONTINUED(s));
      kill(c, SIGTERM); waitpid(c, &s, 0); printf("ended by %d; ", WTERMSIG(s)));
    T("orphans and groups", E("setpgid self", setpgid(0, 0)); E("getpgrp is pid", getpgrp() == getpid()); E("setsid as leader", setsid());
      pid_t c = fork(); if (!c) { printf("child setsid %s; ", er(setsid())); _exit(0); } waitpid(c, 0, 0); E("kill group 0", kill(0, 0)); E("kill nobody", kill(999999, 0)));
    T("rusage of children", pid_t c = fork(); if (!c) { for (volatile long i = 0; i < 20000000; i++); _exit(0); } waitpid(c, 0, 0); struct rusage u; getrusage(RUSAGE_CHILDREN, &u);
      printf("some cpu %d; ", u.ru_utime.tv_sec + u.ru_utime.tv_usec > 0));
    // Signals.
    T("SA_RESTART on a pipe read", int p[2]; pipe(p); struct sigaction a = {0}; a.sa_handler = on; a.sa_flags = SA_RESTART; sigaction(SIGALRM, &a, 0);
      if (!fork()) { usleep(100000); kill(getppid(), SIGALRM); usleep(100000); write(p[1], "y", 1); _exit(0); } char b = 0; E("read", read(p[0], &b, 1)); printf("got %d %c; ", got, b));
    T("no SA_RESTART", int p[2]; pipe(p); struct sigaction a = {0}; a.sa_handler = on; sigaction(SIGALRM, &a, 0);
      if (!fork()) { usleep(100000); kill(getppid(), SIGALRM); _exit(0); } char b = 0; E("read", read(p[0], &b, 1)); printf("got %d; ", got));
    T("sigtimedwait and signalfd", sigset_t s; sigemptyset(&s); sigaddset(&s, SIGUSR1); sigaddset(&s, SIGUSR2); sigprocmask(SIG_BLOCK, &s, 0); struct timespec t = {0, 1000000};
      E("timeout", sigtimedwait(&s, 0, &t)); kill(getpid(), SIGUSR1); E("pending", sigtimedwait(&s, 0, &t)); int f = signalfd(-1, &s, SFD_NONBLOCK);
      struct signalfd_siginfo i; E("empty", read(f, &i, sizeof i)); kill(getpid(), SIGUSR2); E("read", read(f, &i, sizeof i)); printf("signo %u; ", i.ssi_signo));
    T("sigsuspend and pending", sigset_t s, o; sigemptyset(&s); sigaddset(&s, SIGUSR1); sigprocmask(SIG_BLOCK, &s, &o); signal(SIGUSR1, on); kill(getpid(), SIGUSR1);
      sigset_t p; sigpending(&p); printf("pending %d; ", sigismember(&p, SIGUSR1)); E("sigsuspend", sigsuspend(&o)); printf("got %d; ", got));
    T("signal to a zombie, to group", pid_t c = fork(); if (!c) _exit(0); usleep(100000); E("kill zombie", kill(c, SIGTERM)); waitpid(c, 0, 0); E("after reap", kill(c, 0)));
    // poll and epoll.
    T("poll", int p[2]; pipe(p); struct pollfd f[3] = {{p[0], POLLIN}, {p[1], POLLOUT}, {99, POLLIN}}; E("n", poll(f, 3, 0)); printf("%x %x %x; ", f[0].revents, f[1].revents, f[2].revents);
      close(p[1]); E("n", poll(f, 1, 0)); printf("hup %x; ", f[0].revents); E("negative fd ignored", poll(&(struct pollfd){-1, POLLIN}, 1, 0)));
    T("epoll", int e = epoll_create1(0), p[2]; pipe(p); struct epoll_event v = {EPOLLIN | EPOLLET, {.u64 = 7}}; E("add", epoll_ctl(e, EPOLL_CTL_ADD, p[0], &v));
      E("add again", epoll_ctl(e, EPOLL_CTL_ADD, p[0], &v)); E("add self", epoll_ctl(e, EPOLL_CTL_ADD, e, &v)); E("add a file", (close(open("ef", O_CREAT, 0644)), epoll_ctl(e, EPOLL_CTL_ADD, open("ef", 0), &v)));
      write(p[1], "ab", 2); struct epoll_event o[4]; E("wait", epoll_wait(e, o, 4, 0)); printf("data %ld; ", (long)o[0].data.u64); E("edge again", epoll_wait(e, o, 4, 0));
      write(p[1], "c", 1); E("new edge", epoll_wait(e, o, 4, 0)); v.events = EPOLLIN | EPOLLONESHOT; E("mod oneshot", epoll_ctl(e, EPOLL_CTL_MOD, p[0], &v));
      E("once", epoll_wait(e, o, 4, 0)); E("then none", epoll_wait(e, o, 4, 0)); close(p[0]); E("closed is gone", epoll_wait(e, o, 4, 0)); E("del closed", epoll_ctl(e, EPOLL_CTL_DEL, p[0], &v)));
    T("epoll hup", int e = epoll_create1(0), p[2]; pipe(p); struct epoll_event v = {EPOLLIN, {0}}; epoll_ctl(e, EPOLL_CTL_ADD, p[0], &v); close(p[1]); struct epoll_event o;
      E("n", epoll_wait(e, &o, 1, 0)); printf("events %x; ", o.events));
    // clone and exec.
    T("exec", E("missing", execl("/nope", "nope", (char *)0)); E("a dir", execl("/tmp", "tmp", (char *)0)); int f = open("x.sh", O_CREAT | O_TRUNC | O_WRONLY, 0644);
      write(f, "#!/nonexistent/sh\n", 18); close(f); chmod("x.sh", 0755); E("missing interpreter", execl("x.sh", "x.sh", (char *)0)); chmod("x.sh", 0644); E("not executable", execl("x.sh", "x.sh", (char *)0)));
    T("posix_spawn of a missing file", pid_t c; int r = posix_spawn(&c, "/nope", 0, 0, (char *[]){"nope", 0}, environ); printf("returns %s; ", r ? strerrorname_np(r) : "0");
      if (!r) { int s; waitpid(c, &s, 0); printf("exit %d; ", WEXITSTATUS(s)); });
    T("vfork", pid_t c = vfork(); if (!c) _exit(5); int s; waitpid(c, &s, 0); printf("exit %d; ", WEXITSTATUS(s)));
    T("cloexec across exec", int f = open("e", O_RDONLY | O_CLOEXEC); int g = open("e", O_RDONLY); char a[16], b[16]; snprintf(a, 16, "%d", f); snprintf(b, 16, "%d", g); pid_t c = fork();
      if (!c) { execl("/proc/self/exe", "t", "fds", a, b, (char *)0); _exit(99); } waitpid(c, 0, 0));
    return 0;
}
