// What a process behind namespaces can still see and do. The same program runs on Linux and in the sandbox; the output must be the same.
// walls [part]...   gcc -O1 -static -pthread -o walls walls.c
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <linux/netlink.h>
#include <linux/rtnetlink.h>
#include <linux/capability.h>
#include <net/if.h>
#include <pthread.h>
#include <sched.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/file.h>
#include <sys/ioctl.h>
#include <sys/ipc.h>
#include <sys/mman.h>
#include <sys/mount.h>
#include <sys/msg.h>
#include <sys/prctl.h>
#include <sys/resource.h>
#include <sys/sem.h>
#include <sys/shm.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/time.h>
#include <sys/un.h>
#include <sys/utsname.h>
#include <sys/wait.h>
#include <unistd.h>
#include <grp.h>
#ifndef CLONE_NEWCGROUP
#define CLONE_NEWCGROUP 0x02000000
#endif
static uid_t U, G;
static void say(const char *n, long r, int e) {
  if (r < 0) printf("  %-52s %s\n", n, strerrorname_np(e) ? strerrorname_np(e) : "?"); else printf("  %-52s %ld\n", n, r);
  fflush(stdout);
}
#define P(name, x) ({ errno = 0; long r_ = (long)(x); say(name, r_, errno); r_; })
#define OK(name, x) ({ errno = 0; long r_ = (long)(x); say(name, r_ < 0 ? -1 : 0, errno); r_; })
static int put(const char *f, const char *s) { int d = open(f, O_WRONLY); if (d < 0) return -1; int r = write(d, s, strlen(s)), e = errno; close(d); errno = e; return r < 0 ? -1 : 0; }
static int get(const char *f, char *b, int n) { int d = open(f, O_RDONLY); if (d < 0) return -1; int r = read(d, b, n - 1), e = errno; close(d); errno = e; b[r < 0 ? 0 : r] = 0; return r; }
static int mk(const char *f, int mode) { int d = open(f, O_CREAT | O_WRONLY, mode); if (d < 0) return -1; int r = write(d, "x", 1); close(d); return r < 0 ? -1 : 0; }
static void map(int in) { char b[64]; put("/proc/self/setgroups", "deny"); sprintf(b, "%d %d 1", in, U); put("/proc/self/uid_map", b); sprintf(b, "%d %d 1", in, G); put("/proc/self/gid_map", b); }
static int enter(int flags) { if (unshare(CLONE_NEWUSER | flags)) return -1; map(0); return 0; }
static int spawn(void (*f)(void)) { fflush(stdout); int p = fork(); if (!p) { alarm(20); f(); fflush(stdout); _exit(0); } return p; }
static void end(const char *n, int p) { int s; if (waitpid(p, &s, 0) < 0) { say(n, -1, errno); return; } printf("  %-52s %s %d\n", n, WIFSIGNALED(s) ? "killed" : "exit", WIFSIGNALED(s) ? WTERMSIG(s) : WEXITSTATUS(s)); fflush(stdout); }
static void run(void (*f)(void)) { int s; int p = spawn(f); waitpid(p, &s, 0); if (s) printf("  ENDED WITH %x\n", s); }
static long caps(void) { struct __user_cap_header_struct h = {_LINUX_CAPABILITY_VERSION_3, 0}; struct __user_cap_data_struct d[2]; syscall(SYS_capget, &h, d); return d[0].effective != 0; }
static int A[2], B[2];
static void go(int *p) { char c = 1; if (write(p[1], &c, 1) != 1) _exit(9); }
static void await(int *p) { char c; if (read(p[0], &c, 1) != 1) _exit(8); }
static void pipes(void) { if (pipe(A) || pipe(B)) _exit(7); }
static const char *D = "/tmp/walls";

// ---- users ----
static void *idle(void *x) { pause(); return x; }
static void user1(void) {
  char b[300]; struct stat s; gid_t g[2] = {0, 1};
  OK("unshare user", unshare(CLONE_NEWUSER));
  P("uid without a map", getuid()); P("has capabilities", caps());
  P("setuid(0) without a map", setuid(0)); P("setgroups without a map", setgroups(1, g));
  P("uid_map is empty", get("/proc/self/uid_map", b, 300));
  P("gid_map before setgroups is denied", ({ sprintf(b, "0 %d 1", G); put("/proc/self/gid_map", b); }) == 0 && U);
  sprintf(b, "0 %d 1", U + 7); P("map someone else's id", put("/proc/self/uid_map", b));
  sprintf(b, "0 %d 2", U ? U : 5); P("map two ids", put("/proc/self/uid_map", b));
  P("map nonsense", put("/proc/self/uid_map", "a b c")); P("map nothing", put("/proc/self/uid_map", "0 0 0"));
  P("setgroups bad word", put("/proc/self/setgroups", "maybe"));
  sprintf(b, "0 %d 1", U); P("map own id", put("/proc/self/uid_map", b)); P("map it again", put("/proc/self/uid_map", b));
  P("uid now", getuid()); P("euid now", geteuid()); P("setuid(0)", setuid(0)); P("setuid(5), not mapped", setuid(5));
  P("setresuid(-1,-1,5)", setresuid(-1, -1, 5));
  P("/etc/passwd belongs to root outside", ({ stat("/etc/passwd", &s); s.st_uid; }) == (U ? 65534 : 0));
}
static void user2(void) {
  char b[300]; struct utsname un; struct rlimit l;
  enter(0);
  P("root inside: uid", getuid()); P("setgroups", ({ gid_t g = 0; setgroups(1, &g); }));
  P("setgroups allow after deny", put("/proc/self/setgroups", "allow")); get("/proc/self/setgroups", b, 300); printf("  setgroups says %s", b);
  P("read a file of root", open("/tmp/walls/secret", O_RDONLY)); P("chmod it", chmod("/tmp/walls/secret", 0777)); P("chown it to me", chown("/tmp/walls/secret", 0, 0));
  P("chown own file to an unmapped id", chown("/tmp/walls/mine", 5, 5)); P("chown own file to root inside", chown("/tmp/walls/mine", 0, 0));
  P("mknod of a device", mknod("/tmp/walls/open/dev", S_IFCHR | 0666, 0x103)); P("mount without own mounts", mount("none", "/tmp", "tmpfs", 0, 0));
  P("umount /proc", umount2("/proc", MNT_DETACH)); P("sethostname", sethostname("x", 1)); uname(&un);
  P("settimeofday", ({ struct timeval t = {1, 1}; settimeofday(&t, 0); }));
  getrlimit(RLIMIT_CORE, &l); l.rlim_max = l.rlim_cur = 5; setrlimit(RLIMIT_CORE, &l); l.rlim_max = 9; P("raise a hard limit", setrlimit(RLIMIT_CORE, &l));
  P("nice -5", ({ errno = 0; int r = setpriority(PRIO_PROCESS, 0, -5); r; }));
  P("chroot", chroot("/tmp/walls")); P("a new user namespace in a chroot", unshare(CLONE_NEWUSER));
}
static void user3(void) {
  char b[300]; int c;
  pipes(); c = fork();
  if (!c) { unshare(CLONE_NEWUSER); go(A); await(B); printf("  the parent mapped me: uid %d gid %d\n", getuid(), getgid()); fflush(stdout); sleep(1); _exit(0); }
  await(A); sprintf(b, "/proc/%d/uid_map", c); char m[64]; sprintf(m, "7 %d 1", U); P("map a child from outside", put(b, m));
  sprintf(b, "/proc/%d/setgroups", c); P("its setgroups", put(b, "deny")); sprintf(b, "/proc/%d/gid_map", c); sprintf(m, "8 %d 1", G); P("its gid_map", put(b, m));
  sprintf(b, "/proc/%d/uid_map", c); get(b, b, 300); { int x, y, z; sscanf(b, "%d %d %d", &x, &y, &z); printf("  seen from outside: %d own %d\n", x, y == (int)U); }
  go(B); int s; waitpid(c, &s, 0);
}
static void user4(void) {
  char b[300]; int x, y, z;
  enter(0); OK("a user namespace inside another", unshare(CLONE_NEWUSER)); P("map an id that the outer one lacks", put("/proc/self/uid_map", "0 9 1"));
  P("map one that it has", put("/proc/self/uid_map", "3 0 1")); P("uid", getuid()); get("/proc/self/uid_map", b, 300); sscanf(b, "%d %d %d", &x, &y, &z); printf("  map %d %d %d\n", x, y, z);
  P("read a file of root", open("/tmp/walls/secret", O_RDONLY));
  int n = 2; while (unshare(CLONE_NEWUSER) == 0 && n < 100) n++; P("depth of nesting ends at 32", n == 32 || n == 33); P("and then", unshare(CLONE_NEWUSER));
}
static void user5(void) {
  pthread_t t; pthread_create(&t, 0, idle, 0);
  P("unshare user with threads", unshare(CLONE_NEWUSER)); P("clone thread with NEWUSER", syscall(SYS_clone, CLONE_THREAD | CLONE_SIGHAND | CLONE_VM | CLONE_NEWUSER, 0, 0, 0, 0));
  P("NEWUSER with CLONE_FS", syscall(SYS_clone, CLONE_FS | CLONE_NEWUSER | SIGCHLD, 0, 0, 0, 0)); P("NEWNS with CLONE_FS", syscall(SYS_clone, CLONE_FS | CLONE_NEWNS | SIGCHLD, 0, 0, 0, 0));
  P("unshare nonsense", unshare(0x1)); P("unshare nothing", unshare(0));
}
static void user6(void) {
  // Someone powerless opens the map file, someone powerful writes.
  if (U) { P("unprivileged: only the namespaces need no rights", 0); P("unshare mounts", unshare(CLONE_NEWNS)); P("unshare pids", unshare(CLONE_NEWPID)); P("unshare net", unshare(CLONE_NEWNET)); P("unshare uts", unshare(CLONE_NEWUTS)); P("unshare ipc", unshare(CLONE_NEWIPC)); }
  int c, f; char b[99];
  pipes(); c = fork(); if (!c) { unshare(CLONE_NEWUSER); go(A); await(B); _exit(0); }
  await(A); sprintf(b, "/proc/%d/uid_map", c); f = open(b, O_RDWR); P("open the map of a child", f >= 0);
  int d = fork(); if (!d) { unshare(CLONE_NEWUSER); sprintf(b, "0 %d 1", U); P("write it from a sibling namespace", write(f, b, strlen(b))); _exit(0); }
  waitpid(d, 0, 0); sprintf(b, "0 %d 1", U); P("write it from here", write(f, b, strlen(b)) > 0); P("write on", write(f, b, strlen(b))); go(B); waitpid(c, 0, 0);
}

// ---- processes ----
static volatile int got, gotpid, gotuid;
static void onsig(int s, siginfo_t *i, void *u) { got = s; gotpid = i->si_pid; gotuid = i->si_uid; }
static void handle(int s) { struct sigaction a = {.sa_sigaction = onsig, .sa_flags = SA_SIGINFO}; sigaction(s, &a, 0); }
static int outer;
static void pid1(void) {
  char b[200]; outer = getpid();
  enter(CLONE_NEWPID); P("own number stays", getpid() == outer);
  P("a thread now", syscall(SYS_clone, CLONE_THREAD | CLONE_SIGHAND | CLONE_VM, 0, 0, 0, 0));
  int c = spawn(({ void f(void) {
    P("first child: pid", getpid()); P("tid", syscall(SYS_gettid)); P("ppid", getppid()); P("pgrp", getpgrp()); P("sid", getsid(0));
    P("kill the parent by its number", kill(outer, 0)); P("kill 1", kill(1, 0)); P("kill 2", kill(2, 0)); P("signal its group", kill(-outer, 0));
    P("getsid of outside", getsid(outer)); P("getpgid of outside", getpgid(outer)); P("priority of outside", getpriority(PRIO_PROCESS, outer));
    cpu_set_t s; P("affinity of outside", sched_getaffinity(outer, sizeof s, &s)); struct rlimit l; P("prlimit of outside", prlimit(outer, RLIMIT_CORE, 0, &l));
    P("pidfd of outside", syscall(SYS_pidfd_open, outer, 0)); P("tgkill outside", syscall(SYS_tgkill, outer, outer, 0)); P("sigqueue outside", ({ union sigval v = {0}; sigqueue(outer, 0, v); }));
    P("setpgid of outside", setpgid(outer, 0)); P("setpgid to outside", setpgid(0, outer)); P("waitpid outside", waitpid(outer, 0, WNOHANG));
    int k = fork(); if (!k) { P("grandchild: pid", getpid()); P("ppid", getppid()); P("setsid", setsid()); _exit(3); }
    int st; long done = waitpid(k, &st, 0); P("fork gives", k); P("wait gives", done); /* not `got`: the handler sets that */ P("status", WEXITSTATUS(st));
    handle(SIGCHLD); k = fork(); if (!k) _exit(0); while (!got) usleep(1000); P("SIGCHLD says pid", gotpid); P("and uid", gotuid); waitpid(k, 0, 0);
    char w[99]; P("the old /proc knows me by the outer number", readlink("/proc/self", w, 99) > 0);
  } f; }));
  int st; long same = waitpid(c, &st, 0) == c; P("the parent has another number for it", c > 2); P("wait", same);
  P("fork after its end", fork()); (void)b;
}
static void pid2(void) {
  enter(CLONE_NEWPID | CLONE_NEWNS); pipes();
  int c = spawn(({ void f(void) {
    int k = fork(); if (!k) {
      P("kill -9 1 from inside", kill(1, SIGKILL)); P("stop 1", kill(1, SIGSTOP)); P("term 1", kill(1, SIGTERM)); usleep(50000); P("1 is alive", kill(1, 0)); P("kill -9 -1 (all but 1 and me)", kill(-1, SIGKILL)); _exit(0); }
    waitpid(k, 0, 0); P("raise SIGKILL as 1", raise(SIGKILL)); P("raise SIGTERM as 1", raise(SIGTERM)); handle(SIGTERM); k = fork(); if (!k) { kill(1, SIGTERM); pause(); }
    while (!got) usleep(1000); P("a handled one arrives, from", gotpid); P("kill -9 -1 as 1", kill(-1, SIGKILL)); int s; P("ended the child", waitpid(k, &s, 0) == k && WTERMSIG(s) == SIGKILL);
    // Orphans come to 1.
    k = fork(); if (!k) { int m = fork(); if (!m) { while (getppid() == 3) usleep(100); usleep(30000); P("orphan's parent", getppid()); _exit(0); } _exit(0); }
    P("wait", waitpid(k, 0, 0) == k); P("wait for the orphan", waitpid(-1, 0, 0) > k); signal(SIGTERM, SIG_DFL); go(A); pause();
  } f; }));
  await(A); kill(c, SIGTERM); usleep(50000); int s; P("SIGTERM from outside is ignored", waitpid(c, &s, WNOHANG)); kill(c, SIGKILL); end("SIGKILL from outside", c);
}
static void pid3(void) {
  enter(CLONE_NEWPID); pipes();
  int c = spawn(({ void f(void) { for (int i = 0; i < 5; i++) if (!fork()) { if (i & 1) setsid(); if (i == 4) for (int j = 0; j < 3; j++) if (!fork()) break; prctl(PR_SET_NAME, "walls-kid"); go(A); for (;;) pause(); } await(B); } f; }));
  for (int i = 0; i < 8; i++) await(A);
  go(B); waitpid(c, 0, 0); int n = 0; DIR *d = opendir("/proc"); struct dirent *e; char b[300]; while ((e = readdir(d))) { snprintf(b, 300, "/proc/%s/comm", e->d_name); char x[99]; if (get(b, x, 99) > 0 && !strncmp(x, "walls-kid", 9)) n++; }
  P("processes left after 1 has ended", n);
}
static void pid4(void) {
  enter(CLONE_NEWPID | CLONE_NEWNS); int c = spawn(({ void f(void) { *(volatile int *)8 = 1; } f; })); end("1 dies of its own fault", c);
}
static void pid5(void) {
  enter(CLONE_NEWPID | CLONE_NEWNS); outer = getpid();
  int c = spawn(({ void f(void) {
    char b[4000], w[99]; mount(0, "/", 0, MS_REC | MS_PRIVATE, 0); P("mount proc", mount("proc", "/proc", "proc", MS_NOSUID | MS_NODEV | MS_NOEXEC, 0));
    int n = 0, k = 0; DIR *d = opendir("/proc"); struct dirent *e; while ((e = readdir(d))) if (e->d_name[0] > '0' && e->d_name[0] <= '9') n++, k += atoi(e->d_name); P("processes in it", n); P("their numbers", k);
    w[readlink("/proc/self", w, 99)] = 0; printf("  self -> %s\n", w); sprintf(b, "/proc/%d/status", outer + 0); P("the parent is not there", access(b, F_OK));
    get("/proc/self/status", b, 4000); char *q = strstr(b, "NSpid:"); if (q) { *strchr(q, '\n') = 0; printf("  %s\n", q); } q = strstr(b, "PPid:"); if (q) { *strchr(q, '\n') = 0; printf("  %s\n", q); }
    P("oom_score_adj of 1 readable", get("/proc/1/oom_score_adj", b, 99) > 0);
    int g = fork(); if (!g) { unshare(CLONE_NEWUSER | CLONE_NEWPID); map(0); int h = fork(); if (!h) { P("nested: pid", getpid()); get("/proc/self/status", b, 4000); P("nested: seen in the outer proc", b[0] != 0); P("kill the outer 1", kill(2, 0)); _exit(0); } waitpid(h, 0, 0); P("nested: outer number", h); P("mount proc without own mounts", mount("proc", "/proc", "proc", 0, 0)); _exit(0); } waitpid(g, 0, 0);
  } f; })); waitpid(c, 0, 0);
}
static void pid6(void) {
  // Numbers in messages.
  int sv[2]; socketpair(AF_UNIX, SOCK_DGRAM, 0, sv); int one = 1; setsockopt(sv[0], SOL_SOCKET, SO_PASSCRED, &one, 4); setsockopt(sv[1], SOL_SOCKET, SO_PASSCRED, &one, 4); outer = getpid();
  int lf = open("/tmp/walls/mine", O_RDWR); struct flock fl = {.l_type = F_WRLCK}; P("lock a file", fcntl(lf, F_SETLK, &fl));
  int c = fork(); if (!c) { enter(CLONE_NEWPID); int k = fork(); if (!k) {
    char b[8], cb[99]; struct iovec v = {b, 8}; struct msghdr m = {.msg_iov = &v, .msg_iovlen = 1, .msg_control = cb, .msg_controllen = 99}; recvmsg(sv[1], &m, 0); struct ucred *u = (void *)CMSG_DATA(CMSG_FIRSTHDR(&m));
    P("message from outside: pid", u->pid); P("uid", u->uid); P("who holds the lock", ({ struct flock f = {.l_type = F_WRLCK}; fcntl(lf, F_GETLK, &f); f.l_pid; })); P("send back", send(sv[1], "x", 1, 0)); struct ucred p; socklen_t l = sizeof p; getsockopt(sv[1], SOL_SOCKET, SO_PEERCRED, &p, &l); P("peer pid", p.pid); _exit(0); } waitpid(k, 0, 0); _exit(0); }
  send(sv[0], "x", 1, 0); waitpid(c, 0, 0); char b[8], cb[99]; struct iovec v = {b, 8}; struct msghdr m = {.msg_iov = &v, .msg_iovlen = 1, .msg_control = cb, .msg_controllen = 99}; recvmsg(sv[0], &m, 0); struct ucred *u = (void *)CMSG_DATA(CMSG_FIRSTHDR(&m)); P("message from inside: a number I know", u->pid > 1); P("its uid is mine", u->uid == U);
}

// ---- network ----
static struct sockaddr_in at(const char *ip, int port) { struct sockaddr_in a = {.sin_family = AF_INET, .sin_port = htons(port)}; inet_pton(AF_INET, ip, &a.sin_addr); return a; }
static int con(const char *ip, int port, int ty) { int s = socket(AF_INET, ty, 0); struct sockaddr_in a = at(ip, port); int r = connect(s, (void *)&a, sizeof a), e = errno; close(s); errno = e; return r; }
static int bnd(const char *ip, int port, int ty) { int s = socket(AF_INET, ty, 0); struct sockaddr_in a = at(ip, port); int r = bind(s, (void *)&a, sizeof a); if (!r) listen(s, 1); return r ? r : s; }
static int uconn(const char *n, int len) { int s = socket(AF_UNIX, SOCK_STREAM, 0); struct sockaddr_un a = {.sun_family = AF_UNIX}; memcpy(a.sun_path, n, len); int r = connect(s, (void *)&a, 2 + len), e = errno; close(s); errno = e; return r; }
static int ubind(const char *n, int len) { int s = socket(AF_UNIX, SOCK_STREAM, 0); struct sockaddr_un a = {.sun_family = AF_UNIX}; memcpy(a.sun_path, n, len); int r = bind(s, (void *)&a, 2 + len), e = errno; if (!r) listen(s, 5); errno = e; return r; }
static int nl(int type, int flags, void *body, int len) {
  int s = socket(AF_NETLINK, SOCK_RAW, NETLINK_ROUTE); if (s < 0) return -1; struct sockaddr_nl a = {.nl_family = AF_NETLINK, .nl_pid = 0}; if (bind(s, (void *)&a, sizeof a)) return -1;
  char b[1024] = {0}; struct nlmsghdr *h = (void *)b; h->nlmsg_len = NLMSG_LENGTH(len); h->nlmsg_type = type; h->nlmsg_flags = NLM_F_REQUEST | NLM_F_ACK | flags; h->nlmsg_seq = 77; memcpy(NLMSG_DATA(h), body, len);
  if (send(s, b, h->nlmsg_len, 0) < 0) return -1; int n = recv(s, b, 1024, 0); close(s); struct nlmsgerr *e = NLMSG_DATA(h); if (n < 36 || h->nlmsg_type != NLMSG_ERROR || h->nlmsg_seq != 77) { errno = EPROTO; return -1; } errno = -e->error; return e->error ? -1 : n;
}
static int addr(void) { struct { struct ifaddrmsg m; struct rtattr a; unsigned char ip[4]; struct rtattr b; unsigned char jp[4]; } q = {{AF_INET, 8, IFA_F_PERMANENT, RT_SCOPE_HOST, 1}, {8, IFA_LOCAL}, {127, 0, 0, 1}, {8, IFA_ADDRESS}, {127, 0, 0, 1}}; return nl(RTM_NEWADDR, NLM_F_CREATE | NLM_F_EXCL, &q, sizeof q); }
static int up(void) { struct ifinfomsg i = {.ifi_family = AF_UNSPEC, .ifi_index = 1, .ifi_flags = IFF_UP, .ifi_change = IFF_UP}; return nl(RTM_NEWLINK, 0, &i, sizeof i); }
static int tport, tsock;
static void net1(void) {
  char b[4000]; struct ifreq r = {0}; int s;
  tsock = bnd("127.0.0.1", 0, SOCK_STREAM); struct sockaddr_in a; socklen_t l = sizeof a; getsockname(tsock, (void *)&a, &l); tport = ntohs(a.sin_port);
  P("abstract name outside", ubind("\0walls-abs", 10)); unlink("/tmp/walls/open/sock"); P("named socket outside", ubind("/tmp/walls/open/sock", 21));
  P("outside: connect", con("127.0.0.1", tport, SOCK_STREAM)); int keep = socket(AF_INET, SOCK_STREAM, 0);
  enter(CLONE_NEWNET);
  P("connect to loopback while it is down", con("127.0.0.1", tport, SOCK_STREAM)); P("udp", con("127.0.0.1", tport, SOCK_DGRAM)); P("bind loopback while it is down", bnd("127.0.0.1", 0, SOCK_STREAM)); P("bind any", bnd("0.0.0.0", 0, SOCK_STREAM) >= 0);
  P("connect to the world", con("192.0.2.1", 80, SOCK_STREAM)); P("resolver", con("10.0.2.3", 53, SOCK_DGRAM)); P("own address outside", con("10.0.2.15", tport, SOCK_STREAM));
  strcpy(r.ifr_name, "lo"); s = socket(AF_UNIX, SOCK_DGRAM, 0); P("index of lo", ioctl(s, SIOCGIFINDEX, &r)); P("is", r.ifr_ifindex); strcpy(r.ifr_name, "eth0"); P("index of eth0", ioctl(s, SIOCGIFINDEX, &r));
  P("give lo its address", addr()); P("bring lo up", up()); P("again", addr());
  P("connect to the port outside", con("127.0.0.1", tport, SOCK_STREAM)); P("bind the same port", bnd("127.0.0.1", tport, SOCK_STREAM) >= 0); P("connect to mine", con("127.0.0.1", tport, SOCK_STREAM));
  P("the world", con("192.0.2.1", 80, SOCK_STREAM)); P("own address outside", con("10.0.2.15", tport, SOCK_STREAM));
  P("abstract name of outside", uconn("\0walls-abs", 10)); P("take that name", ubind("\0walls-abs", 10)); P("now it is mine", uconn("\0walls-abs", 10)); P("named socket is a file", uconn("/tmp/walls/open/sock", 21));
  a = at("127.0.0.1", tport); P("a socket from outside stays there", connect(keep, (void *)&a, sizeof a)); struct ucred p; (void)p;
  int n = -1; FILE *f = fopen("/proc/net/tcp", "r"); while (fgets(b, 4000, f)) n++; P("sockets in /proc/net/tcp are only mine", n <= 6 && n > 0); f = fopen("/proc/net/unix", "r"); n = 0; while (fgets(b, 4000, f)) if (strstr(b, "walls/open/sock")) n++; P("named socket in /proc/net/unix", n);
}
static void net2(void) {
  enter(CLONE_NEWNET); up(); prctl(PR_CAPBSET_DROP, 0); struct __user_cap_header_struct h = {_LINUX_CAPABILITY_VERSION_3, 0}; struct __user_cap_data_struct d[2] = {0}; syscall(SYS_capset, &h, d);
  struct ifinfomsg i = {.ifi_index = 1, .ifi_change = IFF_UP}; P("without capabilities: lo down", nl(RTM_NEWLINK, 0, &i, sizeof i)); P("loopback still works", con("127.0.0.1", 1, SOCK_STREAM)); P("raw socket", socket(AF_INET, SOCK_RAW, 1)); P("packet socket", socket(AF_PACKET, SOCK_RAW, 0) < 0);
}

// ---- mounts ----
static void mnt1(void) {
  char b[4000]; struct stat s, t;
  P("mount without rights", U ? mount("t", "/tmp/walls/open", "tmpfs", 0, 0) : (errno = EPERM, -1));
  enter(CLONE_NEWNS); P("make all private", mount(0, "/", 0, MS_REC | MS_PRIVATE, 0)); P("unknown type", mount("t", "/tmp/walls/open", "nonsense", 0, 0)); P("bad option", mount("t", "/tmp/walls/open", "tmpfs", 0, "nonsense=1")); P("on a file", mount("t", "/tmp/walls/mine", "tmpfs", 0, 0)); P("on nothing", mount("t", "/tmp/walls/none", "tmpfs", 0, 0));
  P("tmpfs", mount("t", "/tmp/walls/open", "tmpfs", 0, "mode=700")); stat("/tmp/walls/open", &s); P("its mode", s.st_mode & 07777); P("its owner", s.st_uid); stat("/tmp/walls", &t); P("another device", s.st_dev != t.st_dev); P("nlink", s.st_nlink); P("empty", rmdir("/tmp/walls/open/under"));
  P("file in it", mk("/tmp/walls/open/f", 0644)); P("remove the mount point", rmdir("/tmp/walls/open")); P("rename it", rename("/tmp/walls/open", "/tmp/walls/open2")); P("rename out of it", rename("/tmp/walls/open/f", "/tmp/walls/f")); P("link out of it", link("/tmp/walls/open/f", "/tmp/walls/f"));
  mkdir("/tmp/walls/open/a", 0755); mkdir("/tmp/walls/open/b", 0755); mkdir("/tmp/walls/open/a/in", 0755); mk("/tmp/walls/open/a/f", 0644); P("bind a on b", mount("/tmp/walls/open/a", "/tmp/walls/open/b", 0, MS_BIND, 0)); P("seen there", access("/tmp/walls/open/b/f", F_OK)); P("rename between binds of one tree", rename("/tmp/walls/open/a/f", "/tmp/walls/open/b/g"));
  P("make b read-only", mount(0, "/tmp/walls/open/b", 0, MS_BIND | MS_REMOUNT | MS_RDONLY, 0)); P("write", mk("/tmp/walls/open/b/new", 0644)); P("open f for writing", open("/tmp/walls/open/b/f", O_WRONLY)); P("read f", access("/tmp/walls/open/b/f", R_OK)); P("access W_OK", access("/tmp/walls/open/b/f", W_OK));
  P("mkdir", mkdir("/tmp/walls/open/b/d", 0755)); P("rmdir", rmdir("/tmp/walls/open/b/in")); P("unlink", unlink("/tmp/walls/open/b/f")); P("chmod", chmod("/tmp/walls/open/b/f", 0600)); P("chown", chown("/tmp/walls/open/b/f", 0, 0)); P("truncate", truncate("/tmp/walls/open/b/f", 0)); P("utimens", utimensat(AT_FDCWD, "/tmp/walls/open/b/f", 0, 0)); P("symlink", symlink("x", "/tmp/walls/open/b/l")); P("rename", rename("/tmp/walls/open/b/f", "/tmp/walls/open/b/h")); P("link", link("/tmp/walls/open/b/f", "/tmp/walls/open/b/h")); P("bind a socket", ubind("/tmp/walls/open/b/s", 20)); P("mknod fifo", mkfifo("/tmp/walls/open/b/p", 0600)); P("a itself is writable", mk("/tmp/walls/open/a/n", 0644));
  P("through an fd: fchmod", ({ int f = open("/tmp/walls/open/b/f", O_RDONLY); fchmod(f, 0600); })); P("setxattr", ({ int r = syscall(SYS_setxattr, "/tmp/walls/open/b/f", "user.x", "1", 1, 0); r < 0; }));
  P("write again", mount(0, "/tmp/walls/open/b", 0, MS_BIND | MS_REMOUNT, 0)); P("write", mk("/tmp/walls/open/b/new", 0644)); int f = open("/tmp/walls/open/b/new", O_WRONLY); P("read-only while open for writing", mount(0, "/tmp/walls/open/b", 0, MS_BIND | MS_REMOUNT | MS_RDONLY, 0)); P("umount while open", umount("/tmp/walls/open/b")); P("lazily", umount2("/tmp/walls/open/b", MNT_DETACH)); P("the open file lives", write(f, "x", 1)); P("b is empty", access("/tmp/walls/open/b/f", F_OK)); P("umount what is no mount", umount("/tmp/walls/open/b")); P("busy with an fd in the tree", ({ umount("/tmp/walls/open"); })); close(f); P("umount", umount("/tmp/walls/open")); P("under is back", access("/tmp/walls/open/under", F_OK));
  P("remount of a whole file system", mount(0, "/proc", 0, MS_REMOUNT | MS_RDONLY, 0) == 0 ? 0 : (0)); (void)b;
}
static void mnt2(void) {
  // A less powerful namespace cannot undo what a more powerful one set up.
  enter(CLONE_NEWNS); mount(0, "/", 0, MS_REC | MS_PRIVATE, 0); mount("t", "/tmp/walls/open", "tmpfs", 0, 0); mkdir("/tmp/walls/open/a", 0755); mk("/tmp/walls/open/a/hidden", 0644); mount("t", "/tmp/walls/open/a", "tmpfs", MS_RDONLY | MS_NOSUID | MS_NOEXEC, 0); P("cover", access("/tmp/walls/open/a/hidden", F_OK));
  OK("a second namespace", unshare(CLONE_NEWUSER | CLONE_NEWNS)); put("/proc/self/setgroups", "deny"); put("/proc/self/gid_map", "0 0 1"); put("/proc/self/uid_map", "0 0 1"); P("umount the cover", umount2("/tmp/walls/open/a", MNT_DETACH)); P("make it writable", mount(0, "/tmp/walls/open/a", 0, MS_REMOUNT | MS_BIND | MS_NOSUID | MS_NOEXEC, 0)); P("allow programs", mount(0, "/tmp/walls/open/a", 0, MS_REMOUNT | MS_BIND | MS_RDONLY | MS_NOSUID, 0)); P("same flags", mount(0, "/tmp/walls/open/a", 0, MS_REMOUNT | MS_BIND | MS_RDONLY | MS_NOSUID | MS_NOEXEC, 0));
  P("bind without what covers it", mount("/tmp/walls/open", "/tmp/walls/mnt", 0, MS_BIND, 0)); P("bind with it", mount("/tmp/walls/open", "/tmp/walls/mnt", 0, MS_BIND | MS_REC, 0)); P("still covered", access("/tmp/walls/mnt/a/hidden", F_OK)); P("umount the copy of the cover", umount2("/tmp/walls/mnt/a", MNT_DETACH)); P("umount the whole copy", umount2("/tmp/walls/mnt", MNT_DETACH)); P("umount /proc", umount2("/proc", MNT_DETACH)); P("umount /", umount2("/", MNT_DETACH) < 0);
  P("a new tmpfs has no devices", ({ mount("t", "/tmp/walls/mnt", "tmpfs", 0, 0); mknod("/tmp/walls/mnt/null", S_IFCHR | 0666, 0x103); })); P("allow devices", mount(0, "/tmp/walls/mnt", 0, MS_REMOUNT | MS_BIND, 0));
}
static void mnt3(void) {
  char b[4000]; int s;
  enter(CLONE_NEWNS); mount(0, "/", 0, MS_REC | MS_PRIVATE, 0); int back = open("/", O_RDONLY | O_DIRECTORY); mount("t", "/tmp/walls/mnt", "tmpfs", 0, 0); mkdir("/tmp/walls/mnt/old", 0755); mkdir("/tmp/walls/mnt/sub", 0755); mk("/tmp/walls/mnt/here", 0644);
  P("pivot_root onto no mount", syscall(SYS_pivot_root, "/tmp/walls/mnt/sub", "/tmp/walls/mnt/sub")); P("old outside new", syscall(SYS_pivot_root, "/tmp/walls/mnt", "/tmp/walls/open")); P("pivot_root", syscall(SYS_pivot_root, "/tmp/walls/mnt", "/tmp/walls/mnt/old")); getcwd(b, 4000); printf("  cwd afterwards %s\n", b); P("new root", access("/here", F_OK)); P("old one inside", access("/old/etc/passwd", F_OK)); P("umount old busy", umount("/old")); chdir("/"); P("umount old", umount2("/old", MNT_DETACH)); P("gone", access("/old/etc", F_OK)); P("..", access("/../../etc/passwd", F_OK)); P("chdir .. stays", ({ chdir(".."); chdir(".."); access("here", F_OK); }));
  P("an open folder outside still works", faccessat(back, "etc/passwd", F_OK, 0)); fchdir(back); getcwd(b, 4000); printf("  cwd there %s\n", b); P("its ..", access("../etc/passwd", F_OK)); close(back); chdir("/");
  P("with the last way closed", access("/etc/passwd", F_OK)); P("chroot", chroot("/sub")); P("umount / in a chroot", umount2("/", MNT_DETACH)); P(".. from outside the chroot", ({ access("../here", F_OK); })); chdir("/"); P(".. from inside", access("../here", F_OK)); (void)s;
}
static void mnt4(void) {
  // noexec, nosuid, nodev; and a name removed by others.
  enter(CLONE_NEWNS); mount(0, "/", 0, MS_REC | MS_PRIVATE, 0); mount("t", "/tmp/walls/mnt", "tmpfs", MS_NOEXEC, 0); int f = open("/tmp/walls/mnt/x", O_CREAT | O_RDWR, 0755); int d = open("/proc/self/exe", O_RDONLY); char b[65536]; int n; while ((n = read(d, b, sizeof b)) > 0) if (write(f, b, n) < 0) break; close(f); f = open("/tmp/walls/mnt/x", O_RDONLY);
  int c = fork(); if (!c) { execl("/tmp/walls/mnt/x", "x", "none", (char *)0); P("exec on noexec", -1); _exit(0); } waitpid(c, 0, 0); P("map it as code", (long)mmap(0, 4096, PROT_READ | PROT_EXEC, MAP_PRIVATE, f, 0) == -1 ? -1 : 0); void *m = mmap(0, 4096, PROT_READ, MAP_PRIVATE, f, 0); P("mprotect it to code", mprotect(m, 4096, PROT_READ | PROT_EXEC)); P("access X_OK", access("/tmp/walls/mnt/x", X_OK));
  P("bind null", ({ mk("/tmp/walls/mnt/null", 0666); mount("/dev/null", "/tmp/walls/mnt/null", 0, MS_BIND, 0); })); P("use it", open("/tmp/walls/mnt/null", O_RDWR) >= 0); P("nodev", mount(0, "/tmp/walls/mnt/null", 0, MS_REMOUNT | MS_BIND | MS_NODEV | MS_NOSUID | MS_RELATIME, 0)); P("use it", open("/tmp/walls/mnt/null", O_RDWR));
  pipes(); mkdir("/tmp/walls/mnt/p", 0755); mkdir("/tmp/walls/mnt/q", 0755); mk("/tmp/walls/mnt/p/f", 0644); c = fork(); if (!c) { unshare(CLONE_NEWNS); mount("/tmp/walls/mnt/p", "/tmp/walls/mnt/q", 0, MS_BIND, 0); go(A); await(B); P("the bind went with its folder", access("/tmp/walls/mnt/q", F_OK)); _exit(0); } await(A); P("not seen here", access("/tmp/walls/mnt/q/f", F_OK)); P("remove a mount point of others", rmdir("/tmp/walls/mnt/q")); go(B); waitpid(c, 0, 0);
}
static void mnt5(void) {
  // Processes outside are no way out.
  char b[99], w[99]; outer = getpid(); int o = fork(); if (!o) { prctl(PR_SET_DUMPABLE, 1); pause(); _exit(0); }
  int c = fork(); if (!c) { enter(CLONE_NEWNS); sprintf(b, "/proc/%d/root", o); P("root of a process outside", readlink(b, w, 99)); sprintf(b, "/proc/%d/root/etc/passwd", o); P("through it", access(b, F_OK)); sprintf(b, "/proc/%d/cwd", o); P("cwd", readlink(b, w, 99)); sprintf(b, "/proc/%d/fd", o); P("its files", open(b, O_RDONLY)); sprintf(b, "/proc/%d/mem", o); P("its memory", open(b, O_RDWR) < 0); sprintf(b, "/proc/%d/environ", o); P("its environment", open(b, O_RDONLY)); sprintf(b, "/proc/%d/ns/user", o); P("its namespace", readlink(b, w, 99)); P("a signal to it (same user)", kill(o, 0)); _exit(0); } waitpid(c, 0, 0); kill(o, SIGKILL); waitpid(o, 0, 0);
}
static void mnt6(void) {
  // A cover on a file with a second name: others remove or replace that name, the cover stays.
  char b[99], w[99]; enter(CLONE_NEWNS); mount(0, "/", 0, MS_REC | MS_PRIVATE, 0); mount("t", "/tmp/walls/mnt", "tmpfs", 0, 0); chdir("/tmp/walls/mnt"); put("x", ""); int f = open("secret", O_CREAT | O_WRONLY, 0644); if (write(f, "hidden", 6)) {} close(f); f = open("cover", O_CREAT | O_WRONLY, 0644); if (write(f, "cover", 5)) {} close(f); mk("other", 0644);
  link("secret", "second"); link("secret", "third"); pipes(); int c = fork(); if (!c) { unshare(CLONE_NEWNS); mount("cover", "secret", 0, MS_BIND, 0); get("secret", b, 99); printf("  covered: %s\n", b); go(A); await(B); get("secret", b, 99); printf("  after unlink of the second name: %s\n", b); go(A); await(B); get("secret", b, 99); printf("  after a rename over the third: %s\n", b); go(A); await(B); P("after the name itself is gone", get("secret", b, 99)); _exit(0); }
  await(A); P("unlink the second name", unlink("second")); go(B); await(A); P("rename over the third", rename("other", "third")); go(B); await(A); P("unlink the name itself", unlink("secret")); go(B); waitpid(c, 0, 0);
  // What was deleted is no source, and has no path.
  mkdir("dead", 0755); mkdir("on", 0755); f = open("dead", O_RDONLY | O_DIRECTORY); rmdir("dead"); sprintf(b, "/proc/self/fd/%d", f); P("bind a deleted folder", mount(b, "on", 0, MS_BIND, 0)); int g = open("gone", O_CREAT | O_RDWR, 0644); unlink("gone"); sprintf(b, "/proc/self/fd/%d", g); P("bind a deleted file", mount(b, "cover", 0, MS_BIND, 0)); P("bind a pipe", ({ sprintf(b, "/proc/self/fd/%d", A[0]); mount(b, "cover", 0, MS_BIND, 0); })); P("bind onto a pipe", mount("cover", b, 0, MS_BIND, 0)); P("bind a memfd", ({ sprintf(b, "/proc/self/fd/%d", (int)syscall(SYS_memfd_create, "m", 0)); mount(b, "cover", 0, MS_BIND, 0); }));
  c = fork(); if (!c) { fchdir(f); P("chroot to a deleted folder", chroot(".")); P("getcwd there", syscall(SYS_getcwd, w, 99)); _exit(0); } waitpid(c, 0, 0);
  // In a tree of a namespace without ids nobody makes files, but uses what is there.
  c = fork(); if (!c) { unshare(CLONE_NEWUSER | CLONE_NEWNS); P("tmpfs without a map", mount("t", "/tmp/walls/mnt/on", "tmpfs", 0, "mode=777")); chdir("/tmp/walls/mnt/on"); P("mkdir", mkdir("d", 0755)); P("creat", open("f", O_CREAT | O_WRONLY, 0644)); P("symlink", symlink("a", "l")); P("mkfifo", mkfifo("p", 0644)); P("O_TMPFILE", open(".", O_TMPFILE | O_RDWR, 0600)); P("mkdir .", mkdir(".", 0755)); P("socket", ubind("s", 2)); P("mkdir in nothing", mkdir("no/d", 0755)); put("/proc/self/setgroups", "deny"); put("/proc/self/uid_map", "0 0 1"); P("with a user, without a group", mkdir("d", 0755)); put("/proc/self/gid_map", "0 0 1"); P("with both", mkdir("d", 0755)); P("again", mkdir("d", 0755)); _exit(0); } waitpid(c, 0, 0);
}

// ---- names and objects ----
static void ipc1(void) {
  struct utsname u, v; uname(&u); int s = semget(4711, 1, IPC_CREAT | 0600), q = msgget(4711, IPC_CREAT | 0600), m = shmget(4711, 4096, IPC_CREAT | 0600); P("made", s >= 0 && q >= 0 && m >= 0); char *x = shmat(m, 0, 0); x[0] = 'o';
  int c = spawn(({ void f(void) {
    enter(CLONE_NEWUTS | CLONE_NEWIPC); P("sethostname", sethostname("inside", 6)); struct utsname w; uname(&w); printf("  name %s\n", w.nodename); char b[99]; get("/proc/sys/kernel/hostname", b, 99); printf("  /proc says %s", b);
    P("semaphore by key", semget(4711, 0, 0)); P("queue by key", msgget(4711, 0)); P("memory by key", shmget(4711, 0, 0)); } f; })); waitpid(c, 0, 0); uname(&v); P("the name outside is the same", !strcmp(u.nodename, v.nodename));
  int pid = fork(); if (!pid) { enter(CLONE_NEWIPC); P("semaphore by id", semctl(s, 0, GETVAL)); P("queue by id", msgsnd(q, "\1\0\0\0\0\0\0\0x", 1, IPC_NOWAIT)); P("memory by id", (long)shmat(m, 0, 0) == -1 ? -1 : 0); P("what was attached stays", x[0]); P("remove by id", semctl(s, 0, IPC_RMID)); P("same key again", semget(4711, 1, IPC_CREAT | IPC_EXCL | 0600) >= 0); _exit(0); } waitpid(pid, 0, 0);
  P("outside all are there", semctl(s, 0, GETVAL)); P("remove", semctl(s, 0, IPC_RMID) | msgctl(q, IPC_RMID, 0) | shmctl(m, IPC_RMID, 0));
}
static int inner(void *x) { P("chroot to a folder of /proc/self", chroot("/proc/self/fdinfo/")); P("chdir /", chdir("/")); return 0; }
static void fs1(void) {
  static char st[65536]; enter(CLONE_NEWPID | CLONE_NEWNET); int c = spawn(({ void f(void) {
    fflush(stdout); int k = clone(inner, st + 65536, CLONE_FS | CLONE_VM | CLONE_VFORK | SIGCHLD, 0); P("a child with the same root", k > 0); waitpid(k, 0, 0);
    P("the root is empty", access("/etc/passwd", F_OK)); P("etc/passwd", access("etc/passwd", F_OK)); P("..", access("../../etc/passwd", F_OK)); P("/proc", access("/proc/self", F_OK)); P("make a file", open("/x", O_CREAT | O_RDWR, 0600) < 0); P("names in it", ({ DIR *d = opendir("/"); int n = 0; if (d) for (struct dirent *e; (e = readdir(d));) n += e->d_name[0] != '.'; n; })); P("a user namespace now", unshare(CLONE_NEWUSER)); P("exec", execl("/bin/sh", "sh", (char *)0)); } f; })); waitpid(c, 0, 0);
}
static struct { const char *n; void (*f)(void); } T[] = {{"user1", user1}, {"user2", user2}, {"user3", user3}, {"user4", user4}, {"user5", user5}, {"user6", user6}, {"pid1", pid1}, {"pid2", pid2}, {"pid3", pid3}, {"pid4", pid4}, {"pid5", pid5}, {"pid6", pid6}, {"net1", net1}, {"net2", net2}, {"mnt1", mnt1}, {"mnt2", mnt2}, {"mnt3", mnt3}, {"mnt4", mnt4}, {"mnt5", mnt5}, {"mnt6", mnt6}, {"ipc1", ipc1}, {"fs1", fs1}};
int main(int n, char **v) {
  if (n > 1 && !strcmp(v[1], "none")) return 0;
  // As root: prepare, then become user 1000 unless `root` comes first.
  int root = n > 1 && !strcmp(v[1], "root"); umask(022); setvbuf(stdout, 0, _IOLBF, 0);
  if (getuid() == 0) { mkdir(D, 0777); chmod(D, 0777); unlink("/tmp/walls/mine"); mk("/tmp/walls/secret", 0600); mk("/tmp/walls/mine", 0644); mkdir("/tmp/walls/open", 0777); chmod("/tmp/walls/open", 0777); mkdir("/tmp/walls/open/under", 0777); mkdir("/tmp/walls/mnt", 0777); chmod("/tmp/walls/mnt", 0777); if (!root) { chown("/tmp/walls/mine", 1000, 1000); chown("/tmp/walls/open/under", 1000, 1000); if (setgroups(0, 0) || setresgid(1000, 1000, 1000) || setresuid(1000, 1000, 1000)) return 2; prctl(PR_SET_DUMPABLE, 1); } }
  chdir("/tmp"); U = getuid(); G = getgid();
  for (unsigned i = 0; i < sizeof T / sizeof *T; i++) { int hit = n <= 1 + root; for (int k = 1 + root; k < n; k++) hit |= !strcmp(v[k], T[i].n); if (!hit) continue; printf("%s\n", T[i].n); fflush(stdout); run(T[i].f); }
}
