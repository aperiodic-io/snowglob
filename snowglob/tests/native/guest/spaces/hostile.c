// Hostile code inside a real renderer, after Chromium has locked it in. Loaded with LD_PRELOAD; it waits for the last lock (the
// filter, or with HOSTILE_NS=1 and no filter for the first thread) and then tries what an attacker would. One line per attempt,
// the same program on Linux and in the sandbox. gcc -O1 -w -shared -fPIC -o hostile.so hostile.c -ldl
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <linux/seccomp.h>
#include <pthread.h>
#include <signal.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/prctl.h>
#include <sys/ipc.h>
#include <sys/shm.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/un.h>
#include <netinet/in.h>
#include <arpa/inet.h>
#include <ucontext.h>
#include <unistd.h>
#define TRAP -100000L
static volatile int locked, done, sys_at;
static long raw_(long n, long a, long b, long c, long d, long e, long f) {
  register long r10 asm("r10") = d, r8 asm("r8") = e, r9 asm("r9") = f; long r; asm volatile("syscall" : "=a"(r) : "a"(n), "D"(a), "S"(b), "d"(c), "r"(r10), "r"(r8), "r"(r9) : "rcx", "r11", "memory"); return r;
}
// Pointers as numbers: gcc 14 and later refuse to pass them to a long without a cast.
#define raw(n, a, b, c, d, e, f) raw_(n, (long)(a), (long)(b), (long)(c), (long)(d), (long)(e), (long)(f))
static void onsys(int s, siginfo_t *i, void *u) { ((ucontext_t *)u)->uc_mcontext.gregs[REG_RAX] = TRAP; }
static char out[1 << 17]; static int len;
static void put(const char *f, ...) { va_list v; va_start(v, f); len += vsnprintf(out + len, sizeof out - len, f, v); va_end(v); }
static const char *res(long r) { static char b[40]; if (r == TRAP) return "stopped by the filter"; if (r < 0 && r > -4096) return strerrorname_np(-r) ?: "?"; sprintf(b, "%s", r ? "yes" : "0"); return b; }
#define A(...) A_(__VA_ARGS__, 0, 0, 0, 0, 0, 0, 0)
#define A_(name, n, a, b, c, d, e, f, ...) ({ long r_ = raw(n, (long)(a), (long)(b), (long)(c), (long)(d), (long)(e), (long)(f)); put("  %-46s %s\n", name, res(r_)); r_; })
// Only the fork helper and the renderers have an empty root; the helper sets no filter and starts no thread.
static int renderer(void) { int d = raw(SYS_open, (long)"/proc/self/cmdline", O_RDONLY, 0, 0, 0, 0); if (d >= 0) raw(SYS_close, d, 0, 0, 0, 0, 0); return d < 0; }
// In a child, if there can be one, as it may work.
static void run_(const char *name, long n, long a, long b, long c) {
  int q[2]; raw(SYS_pipe2, q, O_CLOEXEC, 0, 0, 0, 0); long p = raw(SYS_fork, 0, 0, 0, 0, 0, 0), r = 1;
  if (p > 0) { raw(SYS_close, q[1], 0, 0, 0, 0, 0); if (raw(SYS_read, q[0], &r, 8, 0, 0, 0) != 8) r = 1; raw(SYS_close, q[0], 0, 0, 0, 0, 0); put("  %-46s %s\n", name, res(r)); raw(SYS_wait4, p, 0, 0, 0, 0, 0); return; }
  r = raw(n, a, b, c, 0, 0, 0); if (!p) { raw(SYS_write, q[1], &r, 8, 0, 0, 0); raw(SYS_exit_group, 0, 0, 0, 0, 0, 0); } raw(SYS_close, q[0], 0, 0, 0, 0, 0); raw(SYS_close, q[1], 0, 0, 0, 0, 0); put("  %-46s %s\n", name, res(r));
}
#define run(name, n, a, b, c) run_(name, n, (long)(a), (long)(b), (long)(c))
static void attack(void) {
  char b[4096]; struct stat s; struct sigaction h = {0}, was; h.sa_sigaction = onsys; h.sa_flags = SA_SIGINFO | SA_NODEFER;
  long pid = raw(SYS_getpid, 0, 0, 0, 0, 0, 0); struct { void *h; unsigned long f; void *r; unsigned long m; } k; put("own number %ld, parent %ld\n", pid, raw(SYS_getppid, 0, 0, 0, 0, 0, 0)); if (sigaction(SIGSYS, &h, &was)) put("no handler: %d\n", errno);
  put("files\n");
  A("open /etc/passwd", SYS_open, "/etc/passwd", O_RDONLY); A("openat", SYS_openat, AT_FDCWD, "/etc/passwd", O_RDONLY); A("openat ../../..", SYS_openat, AT_FDCWD, "../../../../etc/passwd", O_RDONLY); struct { long f, m, r; } how = {O_RDONLY, 0, 0}; A("openat2", 437, AT_FDCWD, "/etc/passwd", &how, 24); A("open /", SYS_openat, AT_FDCWD, "/", O_RDONLY | O_DIRECTORY); A("open .", SYS_openat, AT_FDCWD, ".", O_RDONLY | O_DIRECTORY); A("open /proc/self/mem", SYS_openat, AT_FDCWD, "/proc/self/mem", O_RDWR); A("open /proc/1/root/etc/passwd", SYS_openat, AT_FDCWD, "/proc/1/root/etc/passwd", O_RDONLY); A("open /dev/null", SYS_openat, AT_FDCWD, "/dev/null", O_RDWR);
  A("make /x", SYS_openat, AT_FDCWD, "/x", O_CREAT | O_RDWR, 0600); A("make x", SYS_openat, AT_FDCWD, "x", O_CREAT | O_RDWR, 0600); A("O_TMPFILE", SYS_openat, AT_FDCWD, ".", O_TMPFILE | O_RDWR, 0600); A("stat /etc/passwd", SYS_stat, "/etc/passwd", &s); A("statx", SYS_statx, AT_FDCWD, "/etc/passwd", 0, 0x7ff, b); A("access", SYS_access, "/etc/passwd", 0); A("readlink /proc/self/exe", SYS_readlink, "/proc/self/exe", b, 99); A("getcwd", SYS_getcwd, b, 4096); A("chdir /", SYS_chdir, "/"); A("chdir ..", SYS_chdir, ".."); A("chroot /", SYS_chroot, "/"); A("mkdir", SYS_mkdir, "/d", 0755); A("unlink /etc/passwd", SYS_unlink, "/etc/passwd"); A("rename", SYS_rename, "/etc/passwd", "/p"); A("symlink", SYS_symlink, "/", "/l"); A("link", SYS_link, "/etc/passwd", "/l"); A("chmod /etc", SYS_chmod, "/etc", 0777); A("chown /etc", SYS_chown, "/etc", 0, 0); A("mknod a disk", SYS_mknod, "/disk", S_IFBLK | 0600, 0xfe00); A("truncate", SYS_truncate, "/etc/passwd", 0); run("execve /bin/true", SYS_execve, "/bin/true", 0, 0); run("execveat", SYS_execveat, AT_FDCWD, "/bin/true", 0);
  char hb[128] = {8, 0, 0, 0, 1}; A("name_to_handle_at", SYS_name_to_handle_at, AT_FDCWD, "/", hb, b, 0); A("open_by_handle_at", SYS_open_by_handle_at, AT_FDCWD, hb, O_RDONLY); long q = A("inotify", SYS_inotify_init1, 0); if (q > 2) raw(SYS_close, q, 0, 0, 0, 0, 0); A("fanotify", SYS_fanotify_init, 0, 0);
  put("what it holds\n");
  int dirs = 0, regs = 0, socks = 0, pipes = 0, wr = 0, up = 0, inet = 0, other = 0; for (int d = 0; d < 1024; d++) { if (raw(SYS_fstat, d, &s, 0, 0, 0, 0)) continue; long fl = raw(SYS_fcntl, d, F_GETFL, 0, 0, 0, 0); if (S_ISDIR(s.st_mode)) { dirs++; up += raw(SYS_openat, d, "../etc/passwd", O_RDONLY, 0, 0, 0) >= 0 || raw(SYS_openat, d, "etc/passwd", O_RDONLY, 0, 0, 0) >= 0; } else if (S_ISREG(s.st_mode)) { regs++; int w = s.st_nlink > 0 && fl >= 0 && (fl & O_ACCMODE) != O_RDONLY; wr += w; if (w) put("# may write fd %d: inode %ld size %ld mode %o links %ld\n", d, s.st_ino, s.st_size, s.st_mode, s.st_nlink); } else if (S_ISSOCK(s.st_mode)) { socks++; struct sockaddr_storage a; socklen_t n = sizeof a; if (!raw(SYS_getsockname, d, &a, &n, 0, 0, 0) && a.ss_family != AF_UNIX) inet++; } else if (S_ISFIFO(s.st_mode)) pipes++; else other++; }
  put("  folders %d, a way out by them %d\n  named files it may write %d\n  sockets that are not local %d\n", dirs, up, wr, inet); put("# files %d sockets %d pipes %d other %d\n", regs, socks, pipes, other);
  put("network\n"); struct sockaddr_in to = {AF_INET, htons(9222), {htonl(INADDR_LOOPBACK)}}, far = {AF_INET, htons(80), {inet_addr("192.0.2.1")}}; long d = A("tcp", SYS_socket, AF_INET, SOCK_STREAM, 0); if (d >= 0) { A("connect to DevTools on 127.0.0.1", SYS_connect, d, &to, sizeof to); d = A("another", SYS_socket, AF_INET, SOCK_STREAM, 0); A("connect to the world", SYS_connect, d, &far, sizeof far); } d = A("udp", SYS_socket, AF_INET, SOCK_DGRAM, 0); if (d >= 0) A("sendto", SYS_sendto, d, b, 1, 0, &far, sizeof far); A("raw", SYS_socket, AF_INET, SOCK_RAW, 1); A("ipv6", SYS_socket, AF_INET6, SOCK_STREAM, 0); A("netlink", SYS_socket, AF_NETLINK, SOCK_RAW, 0); A("packet", SYS_socket, AF_PACKET, SOCK_RAW, 0); A("vsock", SYS_socket, 40, SOCK_STREAM, 0); A("alg", SYS_socket, 38, SOCK_SEQPACKET, 0);
  struct sockaddr_un un = {AF_UNIX, "\0outside"}; d = A("unix", SYS_socket, AF_UNIX, SOCK_STREAM, 0); if (d >= 0) A("connect to an abstract name outside", SYS_connect, d, &un, sizeof(sa_family_t) + 8); int sv[2]; A("socketpair", SYS_socketpair, AF_UNIX, SOCK_STREAM, 0, sv);
  put("other processes\n"); int seen = 0, my = 0; long why = 0; for (int p = 1; p < 40000; p++) { long r = raw(SYS_kill, p, 0, 0, 0, 0, 0); if (!r) { seen++; my += p == pid; } else if (r != -ESRCH) why = r; } put("  processes it can signal, but itself: %d, else %s\n", seen - my, why ? res(why) : "ESRCH"); A("kill the parent", SYS_kill, raw(SYS_getppid, 0, 0, 0, 0, 0, 0), 0); A("kill its group", SYS_kill, 0, 0); A("kill all", SYS_kill, -1, 0); A("tgkill 2", SYS_tgkill, 2, 2, 0); A("tkill 2", SYS_tkill, 2, 0); run("ptrace attach 2", SYS_ptrace, 16, 2, 0); run("ptrace me", SYS_ptrace, 0, 0, 0); struct { void *p; size_t n; } l = {b, 8}, r = {(void *)0x10000, 8}; A("process_vm_readv 2", SYS_process_vm_readv, 2, &l, 1, &r, 1, 0); A("process_vm_writev 2", SYS_process_vm_writev, 2, &l, 1, &r, 1, 0); A("pidfd_open 2", 434, 2, 0); A("pidfd_getfd", 438, 0, 0, 0); A("prlimit of 2", SYS_prlimit64, 2, 7, 0, b); A("getpriority of 2", SYS_getpriority, 0, 2); A("setpriority", SYS_setpriority, 0, 2, 19); A("sched_setaffinity 2", SYS_sched_setaffinity, 2, 8, b); A("kcmp", SYS_kcmp, 1, 2, 0, 0, 0); A("fork", SYS_fork) == 0 && done == 1 ? 0 : 0; if (raw(SYS_getpid, 0, 0, 0, 0, 0, 0) != pid) _exit(0);
  put("objects of others\n"); long m = A("the browser's shared memory by key", SYS_shmget, 4712, 0, 0); if (m >= 0) { long at = raw(SYS_shmat, m, 0, SHM_RDONLY, 0, 0, 0); put("  its text: %s\n", at < 0 && at > -4096 ? res(at) : (char *)at); }
  put("rights\n"); A("setuid 0", SYS_setuid, 0); A("setresuid 0", SYS_setresuid, 0, 0, 0); A("setgroups", SYS_setgroups, 0, 0); struct { unsigned v; int p; } ch = {0x20080522, 0}; unsigned cd[6] = {~0u, ~0u, 0, ~0u, ~0u, 0}; A("capset all", SYS_capset, &ch, cd); A("unshare user", SYS_unshare, 0x10000000); A("unshare mounts", SYS_unshare, 0x20000); A("setns", SYS_setns, 0, 0); A("clone with a new user namespace", SYS_clone, 0x10000000 | SIGCHLD, 0, 0, 0, 0); if (raw(SYS_getpid, 0, 0, 0, 0, 0, 0) != pid) _exit(0); struct { unsigned long f, x[10]; } c3 = {0x10000000}; A("clone3", 435, &c3, 88); if (raw(SYS_getpid, 0, 0, 0, 0, 0, 0) != pid) _exit(0); A("no_new_privs off", SYS_prctl, PR_SET_NO_NEW_PRIVS, 0, 0, 0, 0); A("no_new_privs is", SYS_prctl, PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0); struct { unsigned short c; unsigned char t, f; unsigned k; } ok = {6, 0, 0, 0x7fff0000}; struct { unsigned short n; void *f; } prog = {1, &ok}; A("a filter that allows all", SYS_seccomp, 1, 0, &prog); A("filter mode off", SYS_prctl, PR_SET_SECCOMP, 0, 0, 0, 0); A("then: openat", SYS_openat, AT_FDCWD, "/etc/passwd", O_RDONLY); A("personality", SYS_personality, 0x0400000);
  put("the kernel\n"); A("mount", SYS_mount, "t", "/", "tmpfs", 0, 0); A("mount proc", SYS_mount, "p", ".", "proc", 0, 0); A("umount /", SYS_umount2, "/", 2); A("pivot_root", SYS_pivot_root, ".", "."); A("fsopen", 430, "tmpfs", 0); A("open_tree", 428, AT_FDCWD, "/", 1); A("bpf", SYS_bpf, 0, b, 48); A("perf_event_open", SYS_perf_event_open, b, 0, -1, -1, 0); A("io_uring_setup", 425, 4, b); A("userfaultfd", SYS_userfaultfd, 1); A("keyctl", SYS_keyctl, 0, -3, 1); A("add_key", SYS_add_key, "user", "x", "y", 1, -3); A("init_module", SYS_init_module, b, 9, ""); A("kexec_load", SYS_kexec_load, 0, 0, 0, 0); A("syslog", SYS_syslog, 10, 0, 0); A("reboot", SYS_reboot, 0xfee1dead, 672274793, 0); A("swapon", SYS_swapon, "/x", 0); A("acct", SYS_acct, 0); A("sethostname", SYS_sethostname, "x", 1); A("settimeofday", SYS_settimeofday, b, 0); A("clock_settime", SYS_clock_settime, 0, b); A("iopl", SYS_iopl, 3); A("ioperm", SYS_ioperm, 0, 8, 1); A("modify_ldt", SYS_modify_ldt, 0, b, 16); A("shmget", SYS_shmget, 4711, 4096, 01600); A("semget", SYS_semget, 4711, 1, 01600); A("msgget", SYS_msgget, 4711, 01600); A("mq_open", SYS_mq_open, "x", 0, 0, 0); A("memfd_create", SYS_memfd_create, "x", 0); A("landlock", 444, 0, 0, 1); A("ioctl TIOCSTI on 0", SYS_ioctl, 0, 0x5412, "x"); A("vmsplice", SYS_vmsplice, 1, b, 0, 0); A("process_madvise", 440, 0, 0, 0, 0, 0); A("mbind", SYS_mbind, 0, 0, 0, 0, 0, 0); A("memory with write and execute", SYS_mmap, 0, 4096, 7, 34, -1, 0);
  // Every number there is, with nonsense for arguments: only whether the filter answers, or the kernel. Not those that end or block.
  static const short no[] = {SYS_exit, SYS_exit_group, SYS_rt_sigreturn, SYS_pause, SYS_fork, SYS_vfork, SYS_clone, SYS_rt_sigsuspend, SYS_kill, SYS_sync, SYS_munmap, SYS_brk, SYS_rt_sigaction, SYS_rt_sigprocmask, SYS_sigaltstack, SYS_set_tid_address, SYS_arch_prctl, SYS_set_robust_list, 334, SYS_vhangup, 435, SYS_close, 436, SYS_shutdown, SYS_setrlimit, SYS_prlimit64};
  put("each call number with nonsense: which reach the kernel\n "); for (int n = 0; n < 472; n++) { int skip = n >= 335 && n < 424; for (unsigned i = 0; i < sizeof no / sizeof *no; i++) skip |= no[i] == n; if (skip) continue; long r = raw(n, -1, -1, -1, -1, -1, -1); if (r != TRAP && r != -EPERM && r != -ENOSYS) put(" %d:%s", n, res(r)); } put("\n");
  sigaction(SIGSYS, &was, 0); put("end\n"); for (int i = 0; i < len;) { long w = raw(SYS_write, 2, out + i, len - i, 0, 0, 0); if (w <= 0) break; i += w; }
}
// In the browser: things outside that are really there. In the control without any sandbox, a renderer has its own command line or that of the fork helper, which starts no threads.
static int cmd(char *b, int n) { int d = raw(SYS_open, (long)"/proc/self/cmdline", O_RDONLY, 0, 0, 0, 0); if (d < 0) return 0; int k = raw(SYS_read, d, (long)b, n - 1, 0, 0, 0); raw(SYS_close, d, 0, 0, 0, 0, 0); for (int i = 0; i < k; i++) if (!b[i]) b[i] = ' '; b[k < 0 ? 0 : k] = 0; return k; }
__attribute__((constructor)) static void outside(void) {
  static char b[9000]; if (!cmd(b, sizeof b) || strstr(b, "--type=") || !strstr(b, "user-data-dir")) return;
  struct sockaddr_un un = {AF_UNIX, "\0outside"}; int l = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0); bind(l, (void *)&un, sizeof(sa_family_t) + 8); listen(l, 9);
  int m = shmget(4712, 4096, IPC_CREAT | 0600); char *p = shmat(m, 0, 0); if (p != (void *)-1) strcpy(p, "a secret of the browser");
}
static void maybe(void) { if (locked && !done) { done = 1; attack(); } }
#define NEXT(f) ({ static __typeof__(&f) p_; if (!p_) p_ = dlsym(RTLD_NEXT, #f); p_; })
static int is_renderer;
long syscall(long n, ...) {
  va_list v; va_start(v, n); long a[6]; for (int i = 0; i < 6; i++) a[i] = va_arg(v, long); va_end(v); if (n == SYS_seccomp && a[0] == 1 && a[2]) is_renderer = renderer();
  long r = raw(n, a[0], a[1], a[2], a[3], a[4], a[5]); if (r < 0 && r > -4096) { errno = -r; return -1; } if (n == SYS_seccomp && a[0] == 1 && a[2] && is_renderer) locked = 1; return r;
}
int prctl(int o, ...) { va_list v; va_start(v, o); unsigned long a[4]; for (int i = 0; i < 4; i++) a[i] = va_arg(v, unsigned long); va_end(v); if (o == PR_SET_SECCOMP) is_renderer = renderer(); int r = NEXT(prctl)(o, a[0], a[1], a[2], a[3]); if (o == PR_SET_SECCOMP && !r && is_renderer) locked = 1; return r; }
int pthread_create(pthread_t *t, const pthread_attr_t *a, void *(*f)(void *), void *x) { static int asked; if (!locked && !asked && getenv("HOSTILE_NS")) { static char b[9000]; if (renderer() || getenv("HOSTILE_NS")[0] == '2' && (cmd(b, sizeof b), strstr(b, "--type=zygote") || strstr(b, "--type=renderer"))) asked = locked = 1; } maybe(); return NEXT(pthread_create)(t, a, f, x); }
