// Loaded before libc in tests (LD_PRELOAD): writes down what the server does to the files below SNOWGLOB_DISK, and lets the call with a
// given number fail. From the notes disk/model.rs works out what a disk holds after a loss of power. Nothing in the product knows of this.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>
// Both lists are known to model.rs.
enum { WRITE = 1, SYNC, NAMES, CREATE, RENAME, UNLINK, SIZE, READS, DONE };
enum { IO = 1, NOSPACE, SHORT, TORN, STALE, READ };
enum { NONE, OK, FAILED };
struct ev { uint32_t kind, how; uint64_t ino, at, len, all; uint8_t b[]; };
// `kind`: only calls of this kind, `name`: only files that had this in their name when they were opened; 0: all.
static struct { uint64_t head, seen, failed, first, count, mode, kind; char name[16]; } *t;
static uint8_t *notes;
#define ROOM (1ull << 30)
#define FDS 4096
static struct { uint64_t ino; int dir, dsync, plain; char name[40]; } fds[FDS];
static const char *root;
static size_t rootlen;
#define REAL(ret, name, ...) static ret (*r_##name)(__VA_ARGS__)
REAL(int, open64, const char *, int, ...);
REAL(int, close, int);
REAL(ssize_t, pwrite64, int, const void *, size_t, off64_t);
REAL(ssize_t, pread64, int, void *, size_t, off64_t);
REAL(ssize_t, read, int, void *, size_t);
REAL(int, fsync, int);
REAL(int, fdatasync, int);
REAL(int, rename, const char *, const char *);
REAL(int, unlink, const char *);
REAL(int, unlinkat, int, const char *, int);
REAL(int, ftruncate64, int, off64_t);
REAL(int, posix_fallocate, int, off_t, off_t);
REAL(int, fallocate, int, int, off_t, off_t);
static unsigned slow;
__attribute__((constructor)) static void start(void) {
#define GET(name) r_##name = dlsym(RTLD_NEXT, #name)
  GET(open64); GET(close); GET(pwrite64); GET(pread64); GET(read); GET(fsync); GET(fdatasync); GET(rename); GET(unlink); GET(unlinkat); GET(ftruncate64);
  GET(posix_fallocate); GET(fallocate);
  const char *p = getenv("SNOWGLOB_NOTES");
  int f = p ? r_open64(p, O_RDWR | O_CLOEXEC) : -1;
  if (f < 0) return;
  uint8_t *m = mmap(0, ROOM, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_NORESERVE, f, 0);
  r_close(f);
  root = getenv("SNOWGLOB_DISK");
  if (getenv("SNOWGLOB_SLOW")) slow = atoi(getenv("SNOWGLOB_SLOW"));
  if (m == MAP_FAILED || !root) abort();
  rootlen = strlen(root), notes = m, t = (void *)m;
}
static int ours(const char *p) { return t && !strncmp(p, root, rootlen) && (p[rootlen] == '/' || !p[rootlen]); }
// Whether this call is one of those that fail now. `modes`: the ways in which it can.
static int fails(int kind, const char *name, unsigned modes) {
  uint64_t m = __atomic_load_n(&t->mode, __ATOMIC_ACQUIRE);
  if (!m || !(modes >> m & 1) || (t->kind && t->kind != kind) || !strstr(name, t->name)) return 0;
  uint64_t n = __atomic_add_fetch(&t->seen, 1, __ATOMIC_SEQ_CST);
  if (n < t->first || n - t->first >= t->count) return 0;
  __atomic_add_fetch(&t->failed, 1, __ATOMIC_SEQ_CST);
  return m;
}
static struct ev *note(int kind, uint64_t ino, uint64_t at, uint64_t len, uint64_t extra) {
  uint64_t all = (sizeof(struct ev) + extra + 7) & ~7ull, o = __atomic_fetch_add(&t->head, all, __ATOMIC_SEQ_CST) + 4096;
  if (o + all > ROOM) abort();
  struct ev *e = (void *)(notes + o);
  e->all = all, e->ino = ino, e->at = at, e->len = len;
  __atomic_store_n(&e->kind, kind, __ATOMIC_RELEASE);
  return e;
}
// Also as a note of its own: until then a loss of power finds it under way.
static void ended(struct ev *e, int ok) {
  int x = errno;
  __atomic_store_n(&e->how, ok ? OK : FAILED, __ATOMIC_RELEASE);
  note(DONE, 0, (uint8_t *)e - notes - 4096, 0, 0)->how = OK;
  errno = x;
}
static void stop(const char *why) { fprintf(stderr, "disk.c: %s: %m\n", why); abort(); }
static int known(int f) { return t && f >= 0 && f < FDS && fds[f].ino; }
// Local, for the search of the missed note: a call on a file of ours whose opening was not seen.
static int unseen(int f, const char *call) {
  if (!t || f < 0 || f >= FDS || fds[f].ino) return 0;
  char l[40], p[4096];
  snprintf(l, sizeof l, "/proc/self/fd/%d", f);
  ssize_t n = readlink(l, p, sizeof p - 1);
  if (n <= 0) return 0;
  p[n] = 0;
  if (!ours(p)) return 0;
  fprintf(stderr, "disk.c: UNSEEN %s on fd %d, %s; entry name %s plain %d pid %d tid %d\n", call, f, p, fds[f].name, fds[f].plain, getpid(), gettid());
  abort();
}
// Local, for the search: the inode in the table is the one of the descriptor.
static void same(int f, const char *call) {
  struct stat s;
  if (!known(f)) return;
  if (fstat(f, &s)) fprintf(stderr, "disk.c: WRONG %s: fstat of fd %d fails: %m\n", call, f), abort();
  if (s.st_ino != fds[f].ino)
    fprintf(stderr, "disk.c: WRONG %s on fd %d (%s): the table has inode %lu, it is %lu; pid %d tid %d\n", call, f, fds[f].name, fds[f].ino, s.st_ino, getpid(), gettid()), abort();
}
// With SNOWGLOB_SLOW=us a call that waits for the disk takes up to so long, by chance, as on a real one: so they end in any order.
static void waits(void) {
  static __thread unsigned seed;
  if (!slow) return;
  if (!seed) seed = gettid();
  usleep(rand_r(&seed) % slow);
}
static const char *last(const char *p) { return strrchr(p, '/') + 1; }
int open64(const char *p, int how, ...) {
  va_list a; va_start(a, how); int mode = va_arg(a, int); va_end(a);
  if (!ours(p)) return r_open64(p, how, mode);
  struct stat s;
  int is = !stat(p, &s);
  if (how & O_CREAT && !is) {
    int m = fails(CREATE, last(p), 1 << IO | 1 << NOSPACE);
    if (m) return errno = m == IO ? EIO : ENOSPC, -1;
  }
  // Noted before it is done: a file made just before a kill can have the number of an older one, and nobody would miss its note.
  struct ev *e = how & O_CREAT && !is ? note(CREATE, 0, 0, strlen(p), strlen(p)) : 0;
  if (e) memcpy(e->b, p, strlen(p));
  // Local, for the search: SNOWGLOB_SLOW_OPEN=us, a create waits up to so long between its note and the open, as a busy machine may.
  if (e && getenv("SNOWGLOB_SLOW_OPEN")) {
    static __thread unsigned seed;
    if (!seed) seed = gettid();
    usleep(rand_r(&seed) % atoi(getenv("SNOWGLOB_SLOW_OPEN")));
  }
  int f = r_open64(p, how, mode);
  if (f < 0) return e ? ended(e, 0), f : f;
  if (f >= FDS) stop("too many files");
  if (fstat(f, &s)) fprintf(stderr, "disk.c: WRONG open64 %s: fstat of fd %d fails: %m\n", p, f), abort();
  // Local, for the search: the descriptor is the file of this name. Else it was closed and given to another before the fstat.
  {
    struct stat n;
    if (!stat(p, &n) && n.st_ino != s.st_ino)
      fprintf(stderr, "disk.c: WRONG open64 %s: fd %d is inode %lu, the name %lu; pid %d tid %d\n", p, f, s.st_ino, n.st_ino, getpid(), gettid()), abort();
  }
  if (e) {
    e->ino = s.st_ino, ended(e, 1);
  } else if (how & O_TRUNC)
    ended(note(SIZE, s.st_ino, 0, 0, 0), 1);
  fds[f].dir = S_ISDIR(s.st_mode), fds[f].dsync = !!(how & O_DSYNC);
  fds[f].plain = how & O_DIRECT || (how & O_ACCMODE) == O_WRONLY ? r_open64(p, O_RDONLY | O_CLOEXEC) : f;
  strncpy(fds[f].name, last(p), sizeof fds[f].name - 1);
  fds[f].ino = s.st_ino;
  return f;
}
int open(const char *p, int how, ...) {
  va_list a; va_start(a, how); int mode = va_arg(a, int); va_end(a);
  return open64(p, how, mode);
}
int close(int f) {
  if (known(f)) {
    fds[f].ino = 0;
    if (fds[f].plain != f) r_close(fds[f].plain);
  }
  return r_close(f);
}
ssize_t pwrite64(int f, const void *b, size_t n, off64_t o) {
  unseen(f, "pwrite64");
  same(f, "pwrite64");
  if (!known(f) || !n) return r_pwrite64(f, b, n, o);
  int m = fails(WRITE, fds[f].name, 1 << IO | 1 << NOSPACE | 1 << SHORT | 1 << TORN);
  if (m == NOSPACE) return errno = ENOSPC, -1;
  // Through the page cache nothing is known of the disk yet. A write that is durable at once can have reached it, and not have been flushed.
  if (m == IO && !fds[f].dsync) return errno = EIO, -1;
  if (m == SHORT || m == TORN) n = n >= 1024 ? n / 2 & ~511ul : n > 1 && fds[f].plain == f ? n / 2 : n;
  struct ev *e = note(WRITE | fds[f].dsync << 8, fds[f].ino, o, n, 2 * n);
  // What was there before, for a read that returns it.
  ssize_t old = r_pread64(fds[f].plain, e->b + n, n, o);
  if (old < 0) stop("read what was there");
  memcpy(e->b, b, n);
  ssize_t r = r_pwrite64(f, b, n, o);
  if (r != (ssize_t)n) stop("write");
  int bad = m == IO || m == TORN;
  if (fds[f].dsync) waits();
  ended(e, !(bad && fds[f].dsync));
  return bad ? errno = EIO, -1 : r;
}
// The newest write to this place is undone in what was read.
static void stale(int f, uint8_t *b, uint64_t n, uint64_t o) {
  uint64_t end = __atomic_load_n(&t->head, __ATOMIC_SEQ_CST);
  uint64_t ino = fds[f].ino;
  struct ev *last = 0;
  for (uint64_t i = 0; i < end;) {
    struct ev *e = (void *)(notes + 4096 + i);
    if (!e->all) return;
    if ((e->kind & 255) == WRITE && e->how && e->ino == ino && e->at < o + n && o < e->at + e->len) last = e;
    i += e->all;
  }
  for (uint64_t i = 0; last && i < last->len; i++)
    if (last->at + i >= o && last->at + i < o + n) b[last->at + i - o] = last->b[last->len + i];
  // Without this nobody knows what a finding was about.
  if (last) fprintf(stderr, "disk.c: outdated: %s, read %lu+%lu, without the write to %lu+%lu\n", fds[f].name, o, n, last->at, last->len);
}
ssize_t pread64(int f, void *b, size_t n, off64_t o) {
  int m = known(f) && n ? fails(READS, fds[f].name, 1 << READ | 1 << STALE) : 0;
  if (m == READ) return errno = EIO, -1;
  ssize_t r = r_pread64(f, b, n, o);
  if (m == STALE && r > 0) stale(f, b, r, o);
  return r;
}
ssize_t read(int f, void *b, size_t n) {
  if (!known(f) || !n) return r_read(f, b, n);
  int m = fails(READS, fds[f].name, 1 << READ | 1 << STALE);
  if (m == READ) return errno = EIO, -1;
  off64_t o = lseek64(f, 0, SEEK_CUR);
  ssize_t r = r_read(f, b, n);
  if (m == STALE && r > 0) stale(f, b, r, o);
  return r;
}
// What is flushed is what was written before this began. After a failure the kernel counts it as written, and it never gets to the disk.
static int flush(int f, int (*real)(int)) {
  if (!known(f)) return real(f);
  int m = fails(fds[f].dir ? NAMES : SYNC, fds[f].name, 1 << IO | 1 << NOSPACE);
  // Of a directory its name, since those come and go too.
  char p[4096] = "", l[40];
  snprintf(l, sizeof l, "/proc/self/fd/%d", f);
  ssize_t n = fds[f].dir ? readlink(l, p, sizeof p) : 0;
  if (n < 0) stop("readlink");
  struct ev *e = note(fds[f].dir ? NAMES : SYNC, fds[f].ino, 0, n, n);
  memcpy(e->b, p, n);
  waits();
  ended(e, !m);
  return m ? errno = m == IO ? EIO : ENOSPC, -1 : 0;
}
int fsync(int f) { return flush(f, r_fsync); }
int fdatasync(int f) { return flush(f, r_fdatasync); }
int rename(const char *a, const char *b) {
  if (!ours(a)) return r_rename(a, b);
  int m = fails(RENAME, last(a), 1 << IO | 1 << NOSPACE);
  if (m) return errno = m == IO ? EIO : ENOSPC, -1;
  size_t n = strlen(a), k = strlen(b);
  struct ev *e = note(RENAME, 0, n, k, n + k);
  memcpy(e->b, a, n), memcpy(e->b + n, b, k);
  int r = r_rename(a, b);
  ended(e, !r);
  return r;
}
int unlink(const char *p) {
  if (!ours(p)) return r_unlink(p);
  if (fails(UNLINK, last(p), 1 << IO)) return errno = EIO, -1;
  struct ev *e = note(UNLINK, 0, 0, strlen(p), strlen(p));
  memcpy(e->b, p, strlen(p));
  int r = r_unlink(p);
  ended(e, !r);
  return r;
}
// How Rust takes a directory apart.
int unlinkat(int d, const char *p, int how) {
  char l[40], full[8192];
  ssize_t n = 0;
  if (*p != '/' && d != AT_FDCWD) {
    snprintf(l, sizeof l, "/proc/self/fd/%d", d);
    n = readlink(l, full, 4096);
    if (n < 0) return r_unlinkat(d, p, how);
    full[n++] = '/';
  }
  snprintf(full + n, sizeof full - n, "%s", p);
  return how & AT_REMOVEDIR || !ours(full) ? r_unlinkat(d, p, how) : unlink(full);
}
static int size(int f, off64_t n, int (*real)(int, off64_t)) {
  struct ev *e = note(SIZE, fds[f].ino, 0, n, 0);
  int r = real(f, n);
  ended(e, !r);
  return r;
}
int ftruncate64(int f, off64_t n) {
  unseen(f, "ftruncate64");
  same(f, "ftruncate64");
  if (!known(f)) return r_ftruncate64(f, n);
  if (fails(SIZE, fds[f].name, 1 << IO)) return errno = EIO, -1;
  return size(f, n, r_ftruncate64);
}
int posix_fallocate(int f, off_t a, off_t n) {
  unseen(f, "posix_fallocate");
  same(f, "posix_fallocate");
  if (!known(f)) return r_posix_fallocate(f, a, n);
  int m = fails(SIZE, fds[f].name, 1 << IO | 1 << NOSPACE);
  if (m) return m == IO ? EIO : ENOSPC;
  struct stat s;
  fstat(f, &s);
  // Only longer, never shorter; the contents are zeros either way.
  return a + n > s.st_size && size(f, a + n, r_ftruncate64) ? errno : 0;
}
int fallocate(int f, int how, off_t a, off_t n) {
  if (!known(f)) return r_fallocate(f, how, a, n);
  if (how) stop("fallocate with flags");
  int e = posix_fallocate(f, a, n);
  return e ? errno = e, -1 : 0;
}
