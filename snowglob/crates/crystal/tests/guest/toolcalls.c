// What build tools, version control and language runtimes reach for beside plain reads and writes: anonymous files,
// copies between files, space, timestamps, what /proc says of descriptors, event and timer descriptors, inotify.
// One line each, compared with Linux.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/eventfd.h>
#include <sys/inotify.h>
#include <sys/sendfile.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/timerfd.h>
#include <sys/wait.h>
#include <unistd.h>
static const char *er(long r) { return r < 0 ? strerrorname_np(errno) : "ok"; }
#define T(name, ...) do { printf("%s: ", name); pid_t _k = fork(); if (!_k) { alarm(5); __VA_ARGS__; _exit(0); } int _s; waitpid(_k, &_s, 0); if (WIFSIGNALED(_s)) printf("killed by %d", WTERMSIG(_s)); puts(""); } while (0)
#define E(what, x) do { errno = 0; long _r = (long)(x); printf("%s %s %ld; ", what, er(_r), _r < 0 ? -1 : _r); } while (0)
static int mk(const char *n, const char *s) { int f = open(n, O_CREAT | O_TRUNC | O_RDWR, 0644); write(f, s, strlen(s)); return f; }
static long size(int f) { struct stat st; return fstat(f, &st) ? -1 : st.st_size; }
int main(void) {
    setbuf(stdout, 0);
    char dir[] = "/tmp/tcXXXXXX";
    if (!mkdtemp(dir) || chdir(dir)) return 1;
    T("O_TMPFILE", int f = open(".", O_TMPFILE | O_RDWR, 0600); E("open", f >= 0 ? 0 : -1); write(f, "tmp", 3); struct stat st; fstat(f, &st);
      printf("links %ld; ", (long)st.st_nlink); char p[64]; snprintf(p, 64, "/proc/self/fd/%d", f); E("linkat", linkat(AT_FDCWD, p, AT_FDCWD, "kept", AT_SYMLINK_FOLLOW));
      fstat(f, &st); printf("links %ld; ", (long)st.st_nlink); E("without O_RDWR", open(".", O_TMPFILE | O_RDONLY, 0600));
      int g = open(".", O_TMPFILE | O_RDWR | O_EXCL, 0600); snprintf(p, 64, "/proc/self/fd/%d", g); E("excl link", linkat(AT_FDCWD, p, AT_FDCWD, "no", AT_SYMLINK_FOLLOW)));
    T("copy_file_range", int a = mk("a", "0123456789"), b = mk("b", ""); loff_t i = 2, o = 0; E("copy", copy_file_range(a, &i, b, &o, 5, 0)); printf("offsets %ld %ld; ", (long)i, (long)o);
      char s[16] = {0}; pread(b, s, 15, 0); printf("got %s; ", s); i = 0; o = 3; E("overlap in one file", copy_file_range(a, &i, a, &o, 5, 0)); i = 100;
      E("past end", copy_file_range(a, &i, b, 0, 5, 0)); E("flags", copy_file_range(a, 0, b, 0, 5, 1)); E("to a pipe", ({ int p[2]; pipe(p); copy_file_range(a, 0, p[1], 0, 5, 0); })));
    T("sendfile", int a = mk("s", "abcdef"), b = mk("t", ""); off_t o = 1; E("send", sendfile(b, a, &o, 3)); printf("offset %ld size %ld; ", (long)o, size(b));
      o = 10; E("past end", sendfile(b, a, &o, 3)); E("from a pipe", ({ int p[2]; pipe(p); write(p[1], "x", 1); sendfile(b, p[0], 0, 1); })));
    T("fallocate", int f = mk("fa", "abcdefgh"); E("keep size", fallocate(f, FALLOC_FL_KEEP_SIZE, 0, 1 << 16)); printf("size %ld; ", size(f));
      E("grow", fallocate(f, 0, 0, 100)); printf("size %ld; ", size(f)); E("punch", fallocate(f, FALLOC_FL_PUNCH_HOLE | FALLOC_FL_KEEP_SIZE, 2, 3));
      char b[9] = {0}; pread(f, b, 8, 0); printf("now %d %d %d %c; ", b[2], b[3], b[4], b[5]); E("punch without keep", fallocate(f, FALLOC_FL_PUNCH_HOLE, 0, 1));
      E("zero length", fallocate(f, 0, 0, 0)); E("posix_fallocate", posix_fallocate(f, 0, 200)); printf("size %ld; ", size(f)));
    T("timestamps", int f = mk("ts", "x"); struct timespec t[2] = {{1000, 5}, {2000, 7}}; E("utimensat", utimensat(AT_FDCWD, "ts", t, 0)); struct stat st; fstat(f, &st);
      printf("a %ld.%ld m %ld.%ld; ", (long)st.st_atim.tv_sec, st.st_atim.tv_nsec, (long)st.st_mtim.tv_sec, st.st_mtim.tv_nsec); t[0].tv_nsec = UTIME_OMIT; t[1] = (struct timespec){3000, 0};
      E("omit", futimens(f, t)); fstat(f, &st); printf("a %ld m %ld; ", (long)st.st_atim.tv_sec, (long)st.st_mtim.tv_sec); t[0].tv_nsec = 2000000000; E("bad nsec", futimens(f, t));
      symlink("ts", "tl"); struct timespec u[2] = {{5, 0}, {6, 0}}; E("nofollow", utimensat(AT_FDCWD, "tl", u, AT_SYMLINK_NOFOLLOW)); stat("ts", &st); printf("target m %ld; ", (long)st.st_mtim.tv_sec));
    T("statx", int f = mk("sx", "hello"); struct statx x; E("statx", statx(f, "", AT_EMPTY_PATH, STATX_BASIC_STATS, &x)); printf("size %llu mode %o type ok %d; ",
      (unsigned long long)x.stx_size, x.stx_mode & 07777, S_ISREG(x.stx_mode)); E("no path", statx(AT_FDCWD, "", 0, STATX_BASIC_STATS, &x)); E("bad flag", statx(AT_FDCWD, "sx", 0x80000000, 0, &x)));
    T("chmod and chown of links", int f = mk("cm", "x"); close(f); symlink("cm", "cl"); E("fchmodat nofollow", fchmodat(AT_FDCWD, "cl", 0600, AT_SYMLINK_NOFOLLOW));
      E("lchown", lchown("cl", 0, 0)); E("setuid bit kept by root chown", (chmod("cm", 04755), chown("cm", 0, 0))); struct stat st; stat("cm", &st); printf("mode %o; ", st.st_mode & 07777));
    T("/proc/self/fd", int p[2]; pipe(p); char b[64] = {0}, q[64]; snprintf(q, 64, "/proc/self/fd/%d", p[0]); readlink(q, b, 63); printf("pipe %.6s; ", b);
      int f = mk("pf", "x"); snprintf(q, 64, "/proc/self/fd/%d", f); memset(b, 0, 64); readlink(q, b, 63); printf("file ends %s; ", strrchr(b, '/'));
      unlink("pf"); memset(b, 0, 64); readlink(q, b, 63); printf("unlinked ends %s; ", strrchr(b, ' ') ? strrchr(b, ' ') : "?"); E("reopen through it", open(q, O_RDONLY)));
    T("O_APPEND on and off", int f = mk("ap", "abc"); E("set", fcntl(f, F_SETFL, O_APPEND)); lseek(f, 0, SEEK_SET); write(f, "d", 1); E("off", fcntl(f, F_SETFL, 0));
      lseek(f, 0, SEEK_SET); write(f, "X", 1); char b[8] = {0}; pread(f, b, 7, 0); printf("now %s; ", b); E("flags", fcntl(f, F_GETFL) & (O_APPEND | O_ACCMODE)));
    T("eventfd", int e = eventfd(2, EFD_SEMAPHORE | EFD_NONBLOCK); uint64_t v; E("read", read(e, &v, 8)); printf("v %lu; ", (unsigned long)v); read(e, &v, 8);
      E("empty", read(e, &v, 8)); v = UINT64_MAX; E("max", write(e, &v, 8)); v = UINT64_MAX - 1; E("near max", write(e, &v, 8)); E("short", read(e, &v, 4)));
    T("timerfd", int t = timerfd_create(CLOCK_MONOTONIC, TFD_NONBLOCK); struct itimerspec s = {{0, 0}, {0, 200000000}}; E("set", timerfd_settime(t, 0, &s, 0));
      uint64_t n; E("early", read(t, &n, 8)); usleep(250000); E("after", read(t, &n, 8)); printf("n %lu; ", (unsigned long)n); E("bad clock", timerfd_create(99, 0)));
    T("inotify", int i = inotify_init1(IN_NONBLOCK); E("watch", inotify_add_watch(i, ".", IN_CREATE | IN_DELETE)); close(mk("in", "x")); unlink("in");
      char b[4096]; long n = read(i, b, sizeof b); int k = 0; for (char *p = b; p < b + n; k++) { struct inotify_event *e = (void *)p; printf("%s %s; ", e->mask & IN_CREATE ? "create" : e->mask & IN_DELETE ? "delete" : "other", e->name); p += sizeof *e + e->len; }
      E("watch a missing file", inotify_add_watch(i, "nope", IN_ALL_EVENTS)); E("rm bad wd", inotify_rm_watch(i, 99)));
    T("getdents of an emptied dir", mkdir("dd", 0755); close(mk("dd/x", "")); unlink("dd/x"); int d = open("dd", O_RDONLY | O_DIRECTORY); char b[4096]; long n = syscall(SYS_getdents64, d, b, sizeof b);
      int k = 0; for (long o = 0; o < n; k++) o += *(unsigned short *)(b + o + 16); printf("entries %d; ", k); E("rmdir while open", rmdir("dd")); E("getdents after", syscall(SYS_getdents64, d, b, sizeof b)));
    return 0;
}
