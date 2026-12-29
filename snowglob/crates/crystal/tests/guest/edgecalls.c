// The edges of calls that build tools, package managers and test runners meet: locks (OFD, deadlock, ranges), renameat2,
// FIFOs, pipe sizes, tee, the errno of path mistakes, writes with O_APPEND, signals that reset or reap themselves, a value
// queued with a signal, and what is pending or blocked across exec. One line each, compared with Linux.
// Not here: xattrs, which ours keeps none of, as a file system without them (DESIGN.md: set gives ENOTSUP, get ENODATA);
// kill(-1), which on Linux passes over the namespace's pid 1, and that is the program's parent in ours, not natively.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <sys/xattr.h>
#include <unistd.h>
#define T(name, ...) do { printf("%s: ", name); pid_t _k = fork(); if (!_k) { alarm(5); __VA_ARGS__; _exit(0); } int _s; waitpid(_k, &_s, 0); if (WIFSIGNALED(_s)) printf("killed by %d", WTERMSIG(_s)); puts(""); } while (0)
#define E(what, x) do { errno = 0; long _r = (long)(x); printf("%s %s %ld; ", what, _r < 0 ? strerrorname_np(errno) : "ok", _r < 0 ? -1 : _r); } while (0)
#define B(what, x) do { errno = 0; long _r = (long)(x); printf("%s %s; ", what, _r < 0 ? strerrorname_np(errno) : "ok"); } while (0)
static volatile int got, val;
static void on(int s, siginfo_t *i, void *u) { (void)u; got = s; val = i->si_value.sival_int; }
static struct flock lk(short type, off_t at, off_t len) { struct flock l = {.l_type = type, .l_whence = SEEK_SET, .l_start = at, .l_len = len}; return l; }
int main(int argc, char **argv) {
    setbuf(stdout, 0);
    if (argc > 1 && !strcmp(argv[1], "after")) {
        sigset_t s;
        sigpending(&s);
        printf("pending USR1 %d; ", sigismember(&s, SIGUSR1));
        sigprocmask(SIG_BLOCK, 0, &s);
        printf("blocked USR1 %d; ", sigismember(&s, SIGUSR1));
        struct sigaction a;
        sigaction(SIGUSR2, 0, &a);
        printf("USR2 %s; ", a.sa_handler == SIG_IGN ? "ignored" : a.sa_handler == SIG_DFL ? "default" : "handled");
        sigaction(SIGTERM, 0, &a);
        printf("TERM %s; ", a.sa_handler == SIG_IGN ? "ignored" : a.sa_handler == SIG_DFL ? "default" : "handled");
        return 0;
    }
    char dir[] = "/tmp/ecXXXXXX";
    if (!mkdtemp(dir) || chdir(dir)) return 1;
    int f = open("lockme", O_CREAT | O_RDWR, 0644);
    ftruncate(f, 100);
    T("OFD locks", int f = open("lockme", O_RDWR); struct flock l = lk(F_WRLCK, 0, 10); B("set", fcntl(f, F_OFD_SETLK, &l)); int g = open("lockme", O_RDWR);
      struct flock m = lk(F_WRLCK, 5, 10); B("another open file", fcntl(g, F_OFD_SETLK, &m)); m = lk(F_WRLCK, 5, 10); fcntl(g, F_OFD_GETLK, &m);
      printf("GETLK type %d start %ld len %ld pid %d; ", m.l_type, (long)m.l_start, (long)m.l_len, m.l_pid); struct flock p = lk(F_WRLCK, 0, 10); p.l_pid = 1;
      B("with l_pid", fcntl(f, F_OFD_SETLK, &p)); pid_t c = fork(); if (!c) { struct flock q = lk(F_WRLCK, 0, 1); printf("child, same file %s; ", fcntl(f, F_OFD_SETLK, &q) ? strerrorname_np(errno) : "ok"); _exit(0); } waitpid(c, 0, 0));
    T("process locks", struct flock l = lk(F_WRLCK, 0, 10); fcntl(f, F_SETLK, &l); l = lk(F_UNLCK, 3, 2); fcntl(f, F_SETLK, &l);
      pid_t c = fork(); if (!c) { struct flock q = lk(F_WRLCK, 0, 0); fcntl(f, F_GETLK, &q); printf("first %ld+%ld; ", (long)q.l_start, (long)q.l_len);
        q = lk(F_WRLCK, 3, 2); printf("the hole %s; ", fcntl(f, F_SETLK, &q) ? strerrorname_np(errno) : "ok"); q = lk(F_RDLCK, 6, 1); printf("in it %s; ", fcntl(f, F_SETLK, &q) ? strerrorname_np(errno) : "ok"); _exit(0); }
      waitpid(c, 0, 0); int g = open("lockme", O_RDONLY); close(g); c = fork(); if (!c) { struct flock q = lk(F_WRLCK, 0, 1); printf("after another close %s; ", fcntl(f, F_SETLK, &q) ? strerrorname_np(errno) : "ok"); _exit(0); } waitpid(c, 0, 0));
    T("deadlock", struct flock l = lk(F_WRLCK, 0, 1); fcntl(f, F_SETLK, &l); int p[2]; pipe(p); pid_t c = fork();
      if (!c) { struct flock q = lk(F_WRLCK, 1, 1); fcntl(f, F_SETLK, &q); write(p[1], "x", 1); q = lk(F_WRLCK, 0, 1); fcntl(f, F_SETLKW, &q); _exit(0); }
      char x; read(p[0], &x, 1); usleep(100000); struct flock m = lk(F_WRLCK, 1, 1); B("wait for the child's", fcntl(f, F_SETLKW, &m)); kill(c, SIGKILL); waitpid(c, 0, 0));
    T("bad locks", struct flock l = lk(F_WRLCK, 0, 1); int r = open("lockme", O_RDONLY); B("write lock, read only", fcntl(r, F_SETLK, &l)); l = lk(9, 0, 1); B("type 9", fcntl(f, F_SETLK, &l));
      l = lk(F_RDLCK, -5, 1); B("before the start", fcntl(f, F_SETLK, &l)); l = lk(F_RDLCK, 5, -3); B("backwards", fcntl(f, F_SETLK, &l)); l = lk(F_RDLCK, 0, -1); B("backwards past 0", fcntl(f, F_SETLK, &l)));
    T("renameat2", close(open("a", O_CREAT | O_WRONLY, 0644)); close(open("b", O_CREAT | O_WRONLY, 0600)); mkdir("d", 0755);
      B("NOREPLACE", syscall(SYS_renameat2, AT_FDCWD, "a", AT_FDCWD, "b", RENAME_NOREPLACE)); B("EXCHANGE", syscall(SYS_renameat2, AT_FDCWD, "a", AT_FDCWD, "b", RENAME_EXCHANGE));
      struct stat s; stat("a", &s); printf("a now %o; ", s.st_mode & 0777); B("EXCHANGE file and dir", syscall(SYS_renameat2, AT_FDCWD, "a", AT_FDCWD, "d", RENAME_EXCHANGE));
      stat("d", &s); printf("d is a %s; ", S_ISDIR(s.st_mode) ? "dir" : "file"); B("EXCHANGE with nothing", syscall(SYS_renameat2, AT_FDCWD, "a", AT_FDCWD, "none", RENAME_EXCHANGE));
      B("both", syscall(SYS_renameat2, AT_FDCWD, "a", AT_FDCWD, "b", RENAME_EXCHANGE | RENAME_NOREPLACE)); B("flag 8", syscall(SYS_renameat2, AT_FDCWD, "a", AT_FDCWD, "c", 8)));
    T("rename mistakes", mkdir("p", 0755); mkdir("p/q", 0755); close(open("file", O_CREAT | O_WRONLY, 0644)); mkdir("full", 0755); close(open("full/x", O_CREAT | O_WRONLY, 0644)); mkdir("empty", 0755);
      B("into itself", rename("p", "p/q/r")); B("dir over file", rename("p", "file")); B("file over dir", rename("file", "empty")); B("dir over full", rename("p", "full"));
      B("dir over empty", rename("p", "empty")); B("dot", rename(".", "x")); B("same", rename("file", "file")); B("trailing slash of a file", rename("file/", "y")));
    T("path mistakes", mkdir("m", 0755); close(open("plain", O_CREAT | O_WRONLY, 0644)); symlink("loop1", "loop2"); symlink("loop2", "loop1"); symlink("plain", "toplain");
      char longname[300]; memset(longname, 'n', 299); longname[299] = 0;
      B("mkdir again", mkdir("m", 0755)); B("rmdir full", (close(open("m/x", O_CREAT | O_WRONLY, 0644)), rmdir("m"))); B("unlink dir", unlink("m")); B("rmdir file", rmdir("plain"));
      B("rmdir dot", rmdir("m/.")); B("loop", open("loop1", O_RDONLY)); B("long", open(longname, O_RDONLY | O_CREAT, 0644)); B("excl on symlink", open("toplain", O_CREAT | O_EXCL | O_WRONLY, 0644));
      B("creat dir", open("newdir", O_CREAT | O_DIRECTORY | O_RDONLY, 0644)); B("file/", open("plain/", O_RDONLY)); B("creat file/", open("nofile/", O_CREAT | O_WRONLY, 0644));
      B("NOFOLLOW symlink", open("toplain", O_RDONLY | O_NOFOLLOW)); B("link to dir", link("m", "m2")); B("write dir", open("m", O_WRONLY)); B("empty path", open("", O_RDONLY)));
    T("O_APPEND", int a = open("app", O_CREAT | O_RDWR | O_APPEND, 0644); write(a, "abc", 3); pwrite(a, "XY", 2, 0); char b[16] = {0}; pread(a, b, 15, 0); printf("pwrite gives %s; ", b);
      lseek(a, 0, SEEK_SET); write(a, "Z", 1); printf("then at %ld; ", (long)lseek(a, 0, SEEK_CUR)); B("ftruncate", ftruncate(a, 1)); write(a, "q", 1); memset(b, 0, 16); pread(a, b, 15, 0); printf("now %s; ", b));
    T("FIFOs", B("mkfifo", mkfifo("ff", 0644)); B("again", mkfifo("ff", 0644)); B("write nonblock, no reader", open("ff", O_WRONLY | O_NONBLOCK)); int r = open("ff", O_RDONLY | O_NONBLOCK);
      char x; E("read, no writer", read(r, &x, 1)); int w = open("ff", O_WRONLY | O_NONBLOCK); E("read, a writer", read(r, &x, 1)); close(w); E("read after", read(r, &x, 1));
      B("rdwr", open("ff", O_RDWR | O_NONBLOCK)); struct stat s; stat("ff", &s); printf("size %ld; ", (long)s.st_size); B("truncate", truncate("ff", 0)));
    T("pipe sizes", int p[2]; pipe(p); E("size", fcntl(p[0], F_GETPIPE_SZ)); E("set 5000", fcntl(p[0], F_SETPIPE_SZ, 5000)); E("set 1", fcntl(p[1], F_SETPIPE_SZ, 1)); E("size", fcntl(p[1], F_GETPIPE_SZ));
      E("past the max", fcntl(p[0], F_SETPIPE_SZ, 1 << 30)); int f2 = open("lockme", O_RDONLY); E("of a file", fcntl(f2, F_GETPIPE_SZ)); fcntl(p[1], F_SETFL, O_NONBLOCK); char b[4096] = {0}; long n = 0, k;
      while ((k = write(p[1], b, sizeof b)) > 0) n += k; printf("holds %ld %s; ", n, strerrorname_np(errno)); E("shrink below what it holds", fcntl(p[0], F_SETPIPE_SZ, 4096)));
    T("tee", int a[2], b[2]; pipe(a); pipe(b); write(a[1], "hello", 5); E("tee", tee(a[0], b[1], 100, 0)); char x[8] = {0}; read(a[0], x, 8); printf("left %s; ", x); memset(x, 0, 8); read(b[0], x, 8); printf("copy %s; ", x);
      int f2 = open("lockme", O_RDONLY); E("from a file", tee(f2, b[1], 5, 0)); E("same pipe", tee(a[0], a[1], 5, 0)); fcntl(a[0], F_SETFL, O_NONBLOCK); E("empty, nonblock", tee(a[0], b[1], 5, SPLICE_F_NONBLOCK)));
    T("SA_RESETHAND", struct sigaction a = {.sa_sigaction = on, .sa_flags = SA_SIGINFO | SA_RESETHAND}; sigaction(SIGUSR1, &a, 0); raise(SIGUSR1); printf("got %d; ", got);
      struct sigaction o; sigaction(SIGUSR1, 0, &o); printf("then %s flags %x; ", o.sa_handler == SIG_DFL ? "default" : "kept", o.sa_flags & (SA_RESETHAND | SA_SIGINFO)); raise(SIGUSR1));
    T("SIGCHLD ignored", signal(SIGCHLD, SIG_IGN); pid_t c = fork(); if (!c) _exit(4); usleep(100000); int s; E("waitpid", waitpid(c, &s, 0)); E("kill the gone", kill(c, 0)));
    T("SA_NOCLDWAIT", struct sigaction a = {.sa_handler = SIG_DFL, .sa_flags = SA_NOCLDWAIT}; sigaction(SIGCHLD, &a, 0); pid_t c = fork(); if (!c) _exit(4); usleep(100000); E("waitpid", waitpid(-1, 0, 0)));
    T("SA_NOCLDSTOP", struct sigaction a = {.sa_sigaction = on, .sa_flags = SA_SIGINFO | SA_NOCLDSTOP}; sigaction(SIGCHLD, &a, 0); pid_t c = fork(); if (!c) { pause(); _exit(0); } usleep(50000);
      kill(c, SIGSTOP); usleep(100000); printf("on stop %d; ", got); kill(c, SIGKILL); waitpid(c, 0, 0); printf("on death %d; ", got));
    T("a value with the signal", struct sigaction a = {.sa_sigaction = on, .sa_flags = SA_SIGINFO}; sigaction(SIGRTMIN + 1, &a, 0); B("sigqueue", sigqueue(getpid(), SIGRTMIN + 1, (union sigval){.sival_int = 77}));
      printf("value %d; ", val); siginfo_t i = {0}; i.si_code = SI_USER; i.si_value.sival_int = 5; B("rt_sigqueueinfo as SI_USER", syscall(SYS_rt_sigqueueinfo, getpid(), SIGRTMIN + 1, &i));
      i.si_code = SI_QUEUE; B("as SI_QUEUE", syscall(SYS_rt_sigqueueinfo, getpid(), SIGRTMIN + 1, &i)); printf("value %d; ", val); B("signal 0", sigqueue(getpid(), 0, (union sigval){0})); B("signal 65", sigqueue(getpid(), 65, (union sigval){0})));
    T("across exec", sigset_t s; sigemptyset(&s); sigaddset(&s, SIGUSR1); sigprocmask(SIG_BLOCK, &s, 0); raise(SIGUSR1); signal(SIGUSR2, SIG_IGN); struct sigaction a = {.sa_sigaction = on, .sa_flags = SA_SIGINFO}; sigaction(SIGTERM, &a, 0);
      execl("/proc/self/exe", "x", "after", (char *)0); printf("exec %s", strerrorname_np(errno)));
    T("kill edges", B("pid 0, signal 0", kill(0, 0)); B("no such", kill(999999, 0)); B("bad signal", kill(getpid(), 99)); B("group none", killpg(999999, 0)); B("pgid 1 neg", kill(-999999, 0)));
    return 0;
}
