// Loaded before libc in tests (LD_PRELOAD): host calls that fail at random, those of the standard library too. The test
// changes the numbers in the file SNOWGLOB_FAIL while the server runs. Nothing in the product knows of this.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <stdarg.h>
#include <stdlib.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>
// The order is known to fail.rs.
enum { OPEN, CREATE, WRITE, SYNC, RENAME, ALLOCATE, MMAP, ADVISE, THREAD, ACCEPT, WATCH, WAIT, RECVFD, NOTIFY, LIE, N };
// `rate[SLOW]`: so many ms for each flush, in place of a rate.
// `rate[AFTER]`: after so many more flushes every write fails, from the end of the last one on. Counted here, as a test beside it may be late.
enum { AFTER = 30, SLOW = 31 };
// One in `rate[i]` calls fails; 0: none. Of each `rate[i]` calls in a row it is exactly one, and which one is random: so after
// twice as many, one has failed for certain.
static struct { unsigned rate[32]; unsigned long seen[32], failed[32]; } *t;
static int fails(int i, const int *with, int n) {
  if (!t) return 0;
  unsigned long c = __atomic_fetch_add(&t->seen[i], 1, __ATOMIC_RELAXED);
  unsigned r = __atomic_load_n(&t->rate[i], __ATOMIC_RELAXED);
  if (!r) return 0;
  // Another order for each server, as `t` lies elsewhere.
  unsigned long s = (c / r + 1) * 0x9e3779b97f4a7c15UL ^ (unsigned long)t >> 12;
  s ^= s >> 31; s *= 0xbf58476d1ce4e5b9UL; s ^= s >> 27;
  if (c % r != (s >> 8) % r) return 0;
  __atomic_fetch_add(&t->failed[i], 1, __ATOMIC_RELAXED);
  errno = with[(s >> 50) % n];
  return 1;
}
#define F(i, ...) ({ static const int e_[] = {__VA_ARGS__}; fails(i, e_, sizeof e_ / 4); })
// Found once at the start: the filters of the server's threads allow no search.
#define REAL(ret, name, ...) static ret (*r_##name)(__VA_ARGS__)
REAL(int, open64, const char *, int, ...);
REAL(ssize_t, pwrite64, int, const void *, size_t, off64_t);
REAL(int, fsync, int);
REAL(int, fdatasync, int);
REAL(int, rename, const char *, const char *);
REAL(int, posix_fallocate, int, off_t, off_t);
REAL(void *, mmap64, void *, size_t, int, int, int, off64_t);
REAL(int, madvise, void *, size_t, int);
REAL(int, pthread_create, pthread_t *, const pthread_attr_t *, void *(*)(void *), void *);
REAL(int, accept4, int, struct sockaddr *, socklen_t *, int);
REAL(int, epoll_ctl, int, int, int, struct epoll_event *);
REAL(int, epoll_wait, int, struct epoll_event *, int, int);
REAL(long, syscall, long, ...);
REAL(ssize_t, recvmsg, int, struct msghdr *, int);
REAL(int, ioctl, int, unsigned long, ...);
__attribute__((constructor)) static void start(void) {
#define GET(name) r_##name = dlsym(RTLD_NEXT, #name)
  GET(open64); GET(pwrite64); GET(fsync); GET(fdatasync); GET(rename); GET(posix_fallocate); GET(mmap64); GET(madvise);
  GET(pthread_create); GET(accept4); GET(epoll_ctl); GET(epoll_wait); GET(syscall); GET(recvmsg); GET(ioctl);
  const char *p = getenv("SNOWGLOB_FAIL");
  int f = p ? r_open64(p, O_RDWR | O_CLOEXEC) : -1;
  if (f < 0) return;
  void *m = r_mmap64(0, 4096, 3, MAP_SHARED, f, 0);
  close(f);
  if (m != MAP_FAILED) t = m;
}
int open64(const char *p, int how, ...) {
  va_list a; va_start(a, how); int mode = va_arg(a, int); va_end(a);
  if (F(OPEN, EMFILE, ENFILE)) return -1;
  if (how & O_CREAT && F(CREATE, ENOSPC)) return -1;
  return r_open64(p, how, mode);
}
static void wait_for_disk(void) {
  unsigned ms = t ? __atomic_load_n(&t->rate[SLOW], __ATOMIC_RELAXED) : 0;
  if (ms) nanosleep(&(struct timespec){ms / 1000, ms % 1000 * 1000000L}, 0);
}
ssize_t pwrite64(int f, const void *b, size_t n, off64_t o) {
  if (F(WRITE, ENOSPC)) return -1;
  // The disk says that it has done it.
  if (F(LIE, 0)) return n;
  if (t && t->rate[SLOW] && fcntl(f, F_GETFL) & O_DSYNC) wait_for_disk();
  return r_pwrite64(f, b, n, o);
}
static int flushed(int r) {
  unsigned n = t ? __atomic_load_n(&t->rate[AFTER], __ATOMIC_RELAXED) : 0;
  while (n && !__atomic_compare_exchange_n(&t->rate[AFTER], &n, n - 1, 0, __ATOMIC_RELAXED, __ATOMIC_RELAXED));
  if (n == 1) __atomic_store_n(&t->rate[WRITE], 1, __ATOMIC_RELAXED);
  return r;
}
int fsync(int f) { wait_for_disk(); return F(SYNC, ENOSPC, EIO) ? -1 : flushed(r_fsync(f)); }
int fdatasync(int f) { wait_for_disk(); return F(SYNC, ENOSPC, EIO) ? -1 : flushed(r_fdatasync(f)); }
int rename(const char *a, const char *b) { return F(RENAME, ENOSPC) ? -1 : r_rename(a, b); }
int posix_fallocate(int f, off_t a, off_t n) { return F(ALLOCATE, ENOSPC) ? ENOSPC : r_posix_fallocate(f, a, n); }
void *mmap64(void *at, size_t n, int prot, int how, int f, off64_t o) {
  return F(MMAP, ENOMEM) ? MAP_FAILED : r_mmap64(at, n, prot, how, f, o);
}
void *mmap(void *at, size_t n, int prot, int how, int f, off_t o) { return mmap64(at, n, prot, how, f, o); }
int madvise(void *at, size_t n, int how) { return F(ADVISE, ENOMEM, EAGAIN) ? -1 : r_madvise(at, n, how); }
int pthread_create(pthread_t *p, const pthread_attr_t *a, void *(*f)(void *), void *x) {
  return F(THREAD, EAGAIN) ? EAGAIN : r_pthread_create(p, a, f, x);
}
int accept4(int f, struct sockaddr *a, socklen_t *n, int how) {
  return F(ACCEPT, EMFILE, ENFILE, ENOMEM, ECONNABORTED) ? -1 : r_accept4(f, a, n, how);
}
int epoll_ctl(int e, int op, int f, struct epoll_event *v) {
  return op == EPOLL_CTL_ADD && F(WATCH, ENOMEM, ENOSPC) ? -1 : r_epoll_ctl(e, op, f, v);
}
int epoll_wait(int e, struct epoll_event *v, int n, int ms) { return F(WAIT, EINTR) ? -1 : r_epoll_wait(e, v, n, ms); }
long syscall(long nr, ...) {
  va_list l; va_start(l, nr); long a[6];
  for (int i = 0; i < 6; i++) a[i] = va_arg(l, long);
  va_end(l);
  return r_syscall(nr, a[0], a[1], a[2], a[3], a[4], a[5]);
}
// Without room for a descriptor the message comes without it. What stands before it stays, as the sender's pid: Linux puts the
// descriptors last.
ssize_t recvmsg(int f, struct msghdr *m, int how) {
  ssize_t n = r_recvmsg(f, m, how);
  struct cmsghdr *c = n >= 0 && m->msg_control ? CMSG_FIRSTHDR(m) : 0;
  while (c && c->cmsg_type != SCM_RIGHTS) c = CMSG_NXTHDR(m, c);
  if (c && c->cmsg_type == SCM_RIGHTS && F(RECVFD, EMFILE)) {
    for (size_t i = 0; i < (c->cmsg_len - CMSG_LEN(0)) / 4; i++) close(((int *)CMSG_DATA(c))[i]);
    m->msg_controllen = (char *)c - (char *)m->msg_control;
    m->msg_flags |= MSG_CTRUNC;
  }
  return n;
}
int ioctl(int f, unsigned long nr, ...) {
  va_list l; va_start(l, nr); void *a = va_arg(l, void *); va_end(l);
  if (nr == 0xc0502100UL && F(NOTIFY, EINTR)) return -1;
  return r_ioctl(f, nr, a);
}
