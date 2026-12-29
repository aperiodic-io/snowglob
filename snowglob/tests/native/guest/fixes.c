// One check for each fix in ../fixes.patch, each of which fails on the base without it and holds on Linux. ../test.sh runs it.
#define _GNU_SOURCE
#include <sys/prctl.h>
#include <linux/seccomp.h>
#include <linux/filter.h>
#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <linux/netlink.h>
#include <linux/rtnetlink.h>
#include <net/if.h>
#include <poll.h>
#include <pty.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/auxv.h>
#include <sys/inotify.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/vfs.h>
#include <sys/wait.h>
#include <sys/syscall.h>
#include <sys/resource.h>
#include <sys/shm.h>
#include <sys/xattr.h>
#include <time.h>
#include <unistd.h>
static int bad;
#define CHECK(name, c) do { int ok = (c); printf("%s %s\n", ok ? "ok  " : "FAIL", name); fflush(stdout); bad += !ok; } while (0)
static int listener(int port_out[1], int backlog) {
  struct sockaddr_in a = {.sin_family = AF_INET, .sin_addr.s_addr = htonl(INADDR_LOOPBACK)}; socklen_t n = sizeof a;
  int s = socket(AF_INET, SOCK_STREAM, 0); bind(s, (void *)&a, n); listen(s, backlog); getsockname(s, (void *)&a, &n); *port_out = ntohs(a.sin_port); return s;
}
static int mapped_peer(void) {
  int port, s = listener(&port, 5), c = socket(AF_INET6, SOCK_STREAM, 0); if (c < 0) return 1;  // a host without IPv6
  struct sockaddr_in6 to = {.sin6_family = AF_INET6, .sin6_port = htons(port)}, me; inet_pton(AF_INET6, "::ffff:127.0.0.1", &to.sin6_addr);
  if (connect(c, (void *)&to, sizeof to)) return 0;
  struct sockaddr_in6 from; socklen_t n = sizeof from, m = sizeof me; if (accept(s, (void *)&from, &n) < 0) return 0;
  struct sockaddr_in *f = (void *)&from; getsockname(c, (void *)&me, &m);
  return n == 16 && f->sin_family == AF_INET && f->sin_addr.s_addr == htonl(INADDR_LOOPBACK) && !memcmp(&me.sin6_addr, &to.sin6_addr, 16);
}
static int backlog(void) {
  int port, s = listener(&port, 1), c[20], ok = 1; struct sockaddr_in a = {.sin_family = AF_INET, .sin_port = htons(port), .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
  for (int i = 0; i < 20; i++) { c[i] = socket(AF_INET, SOCK_STREAM | SOCK_NONBLOCK, 0); if (connect(c[i], (void *)&a, sizeof a) && errno != EINPROGRESS) ok = 0; }
  for (int i = 0; i < 20; i++) close(c[i]);
  close(s); return ok;
}
static int watch(void) {
  char b[4096]; int i = inotify_init1(IN_NONBLOCK); mkdir("/tmp/wd", 0755); unlink("/tmp/wd/f"); int w = inotify_add_watch(i, "/tmp/wd", IN_CREATE | IN_CLOSE_WRITE | IN_DELETE);
  close(open("/tmp/wd/f", O_CREAT | O_WRONLY, 0644)); unlink("/tmp/wd/f"); struct pollfd p = {i, POLLIN};
  if (poll(&p, 1, 1000) != 1) return 0;
  unsigned seen = 0; for (int n; (n = read(i, b, sizeof b)) > 0;) for (char *q = b; q < b + n;) { struct inotify_event *e = (void *)q; if (e->wd == w && !strcmp(e->name, "f")) seen |= e->mask; q += sizeof *e + e->len; }
  return seen == (IN_CREATE | IN_CLOSE_WRITE | IN_DELETE);
}
static int netlink(void) {
  struct { struct nlmsghdr h; struct rtgenmsg g; } q = {{NLMSG_LENGTH(sizeof(struct rtgenmsg)), RTM_GETLINK, NLM_F_REQUEST | NLM_F_DUMP, 1, 0}, {AF_UNSPEC}};
  char b[16384]; int s = socket(AF_NETLINK, SOCK_RAW, NETLINK_ROUTE); struct pollfd p = {s, POLLIN};
  if (s < 0 || send(s, &q, q.h.nlmsg_len, 0) < 0 || poll(&p, 1, 1000) != 1) return 0;
  int n = recv(s, b, sizeof b, 0); struct nlmsghdr *h = (void *)b; return NLMSG_OK(h, n) && h->nlmsg_type == RTM_NEWLINK && ((struct ifinfomsg *)NLMSG_DATA(h))->ifi_index == 1;
}
static int ifreq(void) {
  struct ifreq r[16], x = {.ifr_name = "lo"}; struct ifconf c = {.ifc_len = sizeof r, .ifc_req = r}; int s = socket(AF_INET, SOCK_DGRAM, 0);
  return !ioctl(s, SIOCGIFCONF, &c) && c.ifc_len >= (int)sizeof *r && !ioctl(s, SIOCGIFFLAGS, &x) && x.ifr_flags & IFF_LOOPBACK && !ioctl(s, SIOCGIFINDEX, &x) && x.ifr_ifindex == 1;
}
static int linked(const char *self) {
  char b[4096] = ""; unlink("/tmp/one"); unlink("/tmp/two"); int fd = open(self, O_RDONLY), o = open("/tmp/one", O_CREAT | O_WRONLY, 0755); struct stat t; fstat(fd, &t);
  char *m = mmap(0, t.st_size, PROT_READ, MAP_PRIVATE, fd, 0); if (write(o, m, t.st_size) != t.st_size) return 0;
  close(o); link("/tmp/one", "/tmp/two"); FILE *f = popen("/tmp/one exe", "r"); if (!fgets(b, sizeof b, f)) return 0;
  pclose(f); return !strcmp(b, "/tmp/one");
}
// Another user's process keeps its program's name, and an unreadable file its events.
static int strangers(void) {
  char n[64], b[256]; int st, q = fork(); if (!q) { pause(); _exit(0); }
  close(open("/tmp/secret", O_CREAT | O_WRONLY, 0600)); sprintf(n, "/proc/%d/exe", q); int root = readlink(n, b, sizeof b) > 0;
  int k = fork(); if (!k) { setgid(1000); setuid(1000); int i = inotify_init1(0); _exit(readlink(n, b, sizeof b) >= 0 || errno != EACCES ? 1 : inotify_add_watch(i, "/tmp/secret", IN_MODIFY) >= 0 || errno != EACCES ? 2 : 0); }
  waitpid(k, &st, 0); kill(q, 9); waitpid(q, 0, 0); unlink("/tmp/secret"); return root && st == 0;
}
static int tmpfile_link(void) {
  char n[64], b[8] = ""; unlink("/tmp/named"); int f = open("/tmp", O_TMPFILE | O_RDWR, 0644), x = open("/tmp", O_TMPFILE | O_RDWR | O_EXCL, 0644), g; if (f < 0 || write(f, "hello", 5) != 5) return 0;
  sprintf(n, "/proc/self/fd/%d", x); if (!linkat(AT_FDCWD, n, AT_FDCWD, "/tmp/named", AT_SYMLINK_FOLLOW)) return 0;
  sprintf(n, "/proc/self/fd/%d", f); if (linkat(AT_FDCWD, n, AT_FDCWD, "/tmp/named", AT_SYMLINK_FOLLOW)) return 0;
  struct stat s; fstat(f, &s); g = open("/tmp/named", O_RDONLY); int ok = s.st_nlink == 1 && read(g, b, 5) == 5 && !strcmp(b, "hello");
  unlink("/tmp/named"); ok = ok && (fcntl(f, F_GETFL) & O_TMPFILE) == O_TMPFILE && (fcntl(x, F_GETFL) & O_TMPFILE) == O_TMPFILE;
  g = open("/tmp", O_TMPFILE | O_RDWR, 0600); ok = ok && !linkat(g, "", AT_FDCWD, "/tmp/named", AT_EMPTY_PATH); unlink("/tmp/named"); return ok && linkat(AT_FDCWD, n, AT_FDCWD, "/tmp/named", AT_SYMLINK_FOLLOW) && errno == ENOENT;
}
static int terminal(void) {
  int m = posix_openpt(O_RDWR | O_NOCTTY); grantpt(m); unlockpt(m); int s = ioctl(m, TIOCGPTPEER, O_RDWR | O_NOCTTY); return s >= 0 && ttyname(s) && !strcmp(ttyname(s), ptsname(m));
}
// Only for the base: what lies above the guest's addresses, and our own pages among them, stays out of reach.
static int refused(unsigned long at, unsigned long len) { return mmap((void *)at, len, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED, -1, 0) == MAP_FAILED; }
static int faults(unsigned long at) { int st; if (!fork()) { *(volatile char *)at = 1; _exit(0); } wait(&st); return WIFSIGNALED(st) && WTERMSIG(st) == SIGSEGV; }
static int wall(void) {
  unsigned long top = 0x700000000000, vdso = getauxval(33), at[] = {vdso, top, 0x720000000000, 0x7ffffffff000, 0x800000000000};  // 0x710000000000 is the control page, which a guest may spoil (evil scribble)
  CHECK("not above the guest's addresses", refused(top, 4096) && refused(top - 4096, 8192) && refused(0x710000000000, 4096) && refused(0x720000000000, 4096));
  CHECK("not over the clock and vdso pages", refused(vdso - 4096, 4096) && refused(vdso, 4096) && refused(vdso - (1 << 20), 2 << 20));
  for (int i = 0; i < 5; i++) { char t[64]; sprintf(t, "no write at %#lx", at[i]); CHECK(t, faults(at[i])); }
  void *p = mmap(0, 4096, PROT_READ, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
  CHECK("no moving there", mremap(p, 4096, 4096, MREMAP_MAYMOVE | MREMAP_FIXED, (void *)0x710000000000) == MAP_FAILED && mremap(p, 4096, 4096, MREMAP_MAYMOVE | MREMAP_FIXED, (void *)vdso) == MAP_FAILED);
  // Growing instead of mapping: brk, a mapping up to our memory and past it, a stack above the wall, System V memory.
  CHECK("no brk up to there", syscall(SYS_brk, top + 4096) < top && syscall(SYS_brk, 0x710000001000) < top && syscall(SYS_brk, -4096ul) < top);
  char *g = mmap((void *)(vdso - (4 << 20)), 4096, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE, -1, 0);
  if (g == MAP_FAILED) g = mmap(0, 4096, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
  CHECK("no mremap past it", mremap(g, 4096, top - (unsigned long)g + 4096, 0) == MAP_FAILED && ({ unsigned long n = 0x720000001000 - (unsigned long)g; char *m = mremap(g, 4096, n, MREMAP_MAYMOVE); m == MAP_FAILED || (unsigned long)m + n <= top; }));
  CHECK("no stack there", mmap((void *)0x710000000000, 1 << 20, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED | MAP_GROWSDOWN | MAP_STACK, -1, 0) == MAP_FAILED && mmap((void *)(top + 4096), 4096, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED | MAP_GROWSDOWN, -1, 0) == MAP_FAILED);
  int id = shmget(IPC_PRIVATE, 4096, 0600); CHECK("no shmat there", shmat(id, (void *)top, 0) == (void *)-1 && shmat(id, (void *)0x710000000000, SHM_REMAP) == (void *)-1); shmctl(id, IPC_RMID, 0);
  int all = 1; for (int i = 1; i < 5; i++) all &= mprotect((void *)at[i], 4096, PROT_READ | PROT_WRITE | PROT_EXEC) == -1; CHECK("no mprotect there", all);
  all = 1; for (int i = 1; i < 5; i++) all &= munmap((void *)at[i], 4096) == -1; CHECK("no munmap there", all);
  int st; if (!fork()) { struct rlimit r = {RLIM_INFINITY, RLIM_INFINITY}; setrlimit(RLIMIT_STACK, &r); volatile char *sp = __builtin_frame_address(0); for (long i = 0; i < 64 << 20; i += 4096) sp[-i] = 1; _exit(3); }
  wait(&st); CHECK("a stack of 64 MB, or a clean end", WIFSIGNALED(st) ? WTERMSIG(st) == SIGSEGV : WEXITSTATUS(st) == 3);
  return bad != 0;
}
// Sums of an address, a length, an offset or a time that don't fit. With overflow checks a wrong one ends our kernel, without them it
// gives a wrong answer. What is asked for is odd, but allowed.
static int low_hint(void) {  // a hint at the very end, for memory below 2 GiB
  char *p = mmap((void *)-4096L, 4096, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_32BIT, -1, 0);
  return p != MAP_FAILED && (unsigned long)p < 1UL << 31 && (*p = 1);
}
static int low_shm(void) {  // the tail of a segment, moved to an address that is smaller than its offset in it
  int id = shmget(IPC_PRIVATE, 32 << 20, IPC_CREAT | 0600); char *p = shmat(id, 0, 0), *at = (char *)0x100000; shmctl(id, IPC_RMID, 0);
  if (p == (void *)-1 || mremap(p + (31 << 20), 4096, 4096, MREMAP_MAYMOVE | MREMAP_FIXED, at) != at) return 0;
  errno = 0; int r = shmdt(at); return r == -1 && errno == EINVAL && !shmdt(p);
}
static int low_stack(void) {  // a page of the stack, moved to where 132 KB below it is nothing, and made longer there
  char *at = (char *)0x10000; pid_t c = fork(); int st;  // in a process of its own, which then lacks that page
  if (!c) { char b[400 << 10]; memset(b, 7, sizeof b); char *p = (char *)(((unsigned long)b + (200 << 10)) & -4096L);
    if (syscall(SYS_mremap, p, 4096, 4096, MREMAP_MAYMOVE | MREMAP_FIXED, at) != (long)at) _exit(3);
    _exit(syscall(SYS_mremap, at, 4096, 8192, 0) == (long)at && at[4095] == 7 ? 0 : 4); }
  waitpid(c, &st, 0); return st == 0;
}
static int far_timer(void) {  // a timer on CPU time that ends when time does
  timer_t t; struct sigevent e = {.sigev_notify = SIGEV_NONE}; struct itimerspec i = {.it_value = {0x7fffffffffffffffL, 0}}, o = {0};
  return !timer_create(CLOCK_PROCESS_CPUTIME_ID, &e, &t) && !timer_settime(t, 0, &i, 0) && !timer_gettime(t, &o) && o.it_value.tv_sec > 1L << 32;
}
// Linux takes the low 32 bits of a call's number; what isn't there is ENOSYS. `syscall(-1)` once ended our kernel, and numbers a bit
// above -10000 ran calls of the generic table: also those that a filter of the guest refuses (here getpid, 172 there).
static long number(long nr) { long r; asm volatile("syscall" : "=a"(r) : "a"(nr), "D"(0), "S"(0), "d"(0) : "rcx", "r11", "memory"); return r; }
static int numbers(void) {
  long none[] = {-1, -2, -9999, -10000, -10000 + 172, -10001, 1000, 9999, 10172, 1L << 31, (1L << 32) - 1};
  for (int i = 0; i < sizeof none / sizeof *none; i++) if (number(none[i]) != -ENOSYS) return 0;
  return number((1L << 32) + 39) == getpid();
}
static int past_filter(void) {
  int st, k = fork();
  if (!k) {
    struct sock_filter f[] = {{0x20, 0, 0, 0}, {0x15, 0, 1, 39}, {6, 0, 0, 0x50000 | EPERM}, {6, 0, 0, 0x7fff0000}};
    if (prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) || prctl(PR_SET_SECCOMP, 2, &(struct sock_fprog){4, f})) _exit(1);
    if (number(39) != -EPERM || number((1L << 32) + 39) != -EPERM) _exit(2);
    for (long n = -11000; n < 0; n++) if (number(n) != -ENOSYS) _exit(3);
    _exit(0);
  }
  waitpid(k, &st, 0); return st == 0;
}
static int sums(void) {
  CHECK("numbers of calls that don't exist", numbers()); CHECK("no number leads past a filter", past_filter());
  CHECK("a hint at the end of all addresses, below 2 GiB", low_hint()); CHECK("the tail of a shared segment at a low address", low_shm());
  CHECK("a page of the stack at a low address", low_stack()); CHECK("a timer that ends when time does", far_timer());
  return bad != 0;
}
int main(int c, char **v) {
  if (c > 1 && !strcmp(v[1], "sums")) return sums();
  if (c > 1 && !strcmp(v[1], "wall")) return wall();
  if (c > 1) { char b[4096] = ""; if (readlink("/proc/self/exe", b, sizeof b - 1) < 0) return 1; fputs(b, stdout); return 0; }
  int none = MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE;
  char *want = (void *)0x200000000000, *p = mmap(want, 1ul << 40, PROT_READ | PROT_WRITE, none, -1, 0);
  CHECK("mapping where asked, above 2^38", p == want); if (p != MAP_FAILED) { p[1ul << 39] = 7; CHECK("memory there, also after fork", ({ int st, k = fork(); if (!k) _exit(p[1ul << 39]); waitpid(k, &st, 0); WEXITSTATUS(st) == 7; })); }
  char *big = mmap(0, 8ul << 40, PROT_NONE, none, -1, 0); CHECK("8 TiB reserved", big != MAP_FAILED);
  CHECK("IPv4 listener, dual stack client", mapped_peer()); CHECK("more connects than the backlog", backlog());
  CHECK("inotify", watch()); CHECK("netlink: links", netlink()); CHECK("interfaces by ioctl", ifreq());
  CHECK("/proc/self/exe with hard links", linked(v[0])); CHECK("ttyname of TIOCGPTPEER", terminal());
  CHECK("nothing for strangers", strangers());
  CHECK("a name for an O_TMPFILE file", tmpfile_link());
  char b[256]; CHECK("listxattr", listxattr("/", b, sizeof b) >= 0 || errno == ERANGE);
  struct statfs f; CHECK("root is not tmpfs", !statfs("/", &f) && f.f_type != 0x01021994);
  int port, s = listener(&port, 1); socklen_t n = sizeof b; CHECK("getsockopt IP_OPTIONS", !getsockopt(s, IPPROTO_IP, 4, b, &n) && n == 0);
  sums();
  printf("%d failed\n", bad); return bad != 0;
}
