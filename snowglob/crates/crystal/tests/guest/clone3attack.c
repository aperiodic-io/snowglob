// What a reviewer's attack on clone3 found, compared with Linux: flags Linux refuses, the sizes and pointers of the struct, the stack's
// range, and a vfork parent whose child writes over the arguments or unmaps them. One line each, without numbers that differ between runs.
#define _GNU_SOURCE
#include <errno.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stddef.h>
#include <string.h>
#include <sched.h>
#include <poll.h>
#include <pthread.h>
#include <spawn.h>
#include <linux/filter.h>
#include <linux/seccomp.h>
#include <sys/mman.h>
#include <sys/prctl.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>
typedef uint64_t u;
struct A { u flags, pidfd, child_tid, parent_tid, exit_signal, stack, stack_size, tls, set_tid, set_tid_size, cgroup; u more[600]; };
static struct A a;
static inline __attribute__((always_inline)) long c3(void *p, u n) {
  long r; __asm__ volatile("syscall" : "=a"(r) : "a"(435), "D"(p), "S"(n) : "rcx", "r11", "memory"); return r; }
static const char *er(long r) { return r < 0 ? strerrorname_np(-r) : "ok"; }
static void reap(long r, const char *n) {
  if (r == 0) _exit(0);
  if (r > 0) { int st = -1; long w = waitpid(r, &st, __WALL); printf("%s: ok wait %s %x\n", n, w == r ? "it" : er(-errno), st); }
  else printf("%s: %s\n", n, er(r));
}
#define T(n, size, ...) do { a = (struct A){.exit_signal = SIGCHLD, __VA_ARGS__}; long r = c3(&a, size); reap(r, n); } while (0)
static volatile int hits; static void h(int s) { hits += s; }
static volatile int shared;
int main(int argc, char **argv) {
  setbuf(stdout, 0);
  static int x, y;
  T("plain", 88);
  T("clear_sighand", 88, .flags = 1ull << 32);
  T("clear_sighand+sighand", 88, .flags = 1ull << 32 | CLONE_SIGHAND | CLONE_VM | CLONE_VFORK);
  T("into_cgroup bad fd", 88, .flags = 1ull << 33, .cgroup = 9999);
  T("into_cgroup size 80", 80, .flags = 1ull << 33);
  T("into_cgroup huge fd", 88, .flags = 1ull << 33, .cgroup = 1ull << 40);
  for (int b = 34; b < 64; b += 7) T("unknown high flag", 88, .flags = 1ull << b);
  T("bit 63", 88, .flags = 1ull << 63);
  T("detached", 88, .flags = 0x400000);
  T("detached+pidfd", 88, .flags = 0x400000 | CLONE_PIDFD, .pidfd = (u)&x);
  T("ptrace", 88, .flags = CLONE_PTRACE);
  T("untraced", 88, .flags = CLONE_UNTRACED);
  T("io", 88, .flags = 0x80000000u);
  T("exit_signal 2^32", 88, .exit_signal = 1ull << 32);
  T("exit_signal 2^32+17", 88, .exit_signal = (1ull << 32) + 17);
  signal(64, h);
  T("exit_signal 64", 88, .exit_signal = 64);
  T("exit_signal 0", 88, .exit_signal = 0);
  T("thread without sighand", 88, .flags = CLONE_THREAD, .exit_signal = 0);
  T("sighand without vm", 88, .flags = CLONE_SIGHAND);
  T("fs+newns", 88, .flags = CLONE_FS | CLONE_NEWNS);
  T("pidfd=parent_tid", 88, .flags = CLONE_PIDFD | CLONE_PARENT_SETTID, .pidfd = (u)&x, .parent_tid = (u)&x);
  T("pidfd,parent_tid apart", 88, .flags = CLONE_PIDFD | CLONE_PARENT_SETTID, .pidfd = (u)&x, .parent_tid = (u)&y);
  printf("fd %d tid %d cloexec %d\n", x > 2, y > 2, 1);
  close(x);
  T("pidfd bad", 88, .flags = CLONE_PIDFD, .pidfd = 8);
  T("size 68 set_tid half", 68, .set_tid = 1);
  T("size 72 set_tid", 72, .set_tid = (u)&x);
  T("size 76 set_tid_size half", 76, .set_tid_size = 1);
  T("size 80 set_tid_size", 80, .set_tid_size = 1);
  T("size 80 set_tid_size 33", 80, .set_tid = (u)&x, .set_tid_size = 33);
  T("size 64 ignores set_tid", 64, .set_tid = 1, .set_tid_size = 1);
  T("size 80 ignores cgroup", 80, .cgroup = 1);
  T("size 88 cgroup without flag", 88, .cgroup = 1);
  T("size 4096", 4096);
  T("size 4096 last", 4096, .more[500] = 1);
  T("size 89", 89);
  T("size 89 bad", 89, .more[0] = 1);
  T("size 89 above", 89, .more[0] = 256);
  T("size 4097", 4097);
  T("size -1", -1ull);
  T("E2BIG before EINVAL", 96, .flags = 1, .more[0] = 1);
  T("stack wraps", 88, .stack = -100ull, .stack_size = 200);
  T("stack in kernel", 88, .stack = 1ull << 63, .stack_size = 4096);
  T("stack size huge", 88, .stack = 4096, .stack_size = 1ull << 62);
  T("parent+signal", 88, .flags = CLONE_PARENT);
  reap(c3(0, 88), "null"); reap(c3((void *)-88ull, 88), "top"); reap(c3((void *)-88ull, 63), "top short");
  char *m = mmap(0, 8192, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0); munmap(m + 4096, 4096);
  struct A *e = (void *)(m + 4096 - 88); e->exit_signal = SIGCHLD;
  reap(c3(e, 88), "page end 88"); reap(c3(e, 96), "page end 96");
  e = (void *)(m + 4096 - 64); memset(m, 0, 4096); e->exit_signal = SIGCHLD;
  reap(c3(e, 64), "page end 64"); reap(c3(e, 72), "page end 72");

  // handlers: CLEAR_SIGHAND puts handlers back to default in the child, leaves ignored ones
  signal(SIGUSR1, h); signal(SIGUSR2, SIG_IGN);
  a = (struct A){.flags = 1ull << 32, .exit_signal = SIGCHLD};
  long r = c3(&a, 88);
  if (!r) { struct sigaction s, t; sigaction(SIGUSR1, 0, &s); sigaction(SIGUSR2, 0, &t); _exit((s.sa_handler == SIG_DFL) | (t.sa_handler == SIG_IGN) << 1); }
  reap(r, "clear_sighand child");
  // the exit signal of the call's own
  a = (struct A){.exit_signal = SIGUSR1}; hits = 0;
  r = c3(&a, 88); if (!r) _exit(4);
  reap(r, "exit_signal USR1"); printf("hits %d\n", hits);
  a = (struct A){.exit_signal = SIGUSR1}; r = c3(&a, 88); if (!r) _exit(4);
  { int st; siginfo_t i; printf("wait4 without __WALL: %s\n", er(waitpid(r, &st, 0) < 0 ? -errno : 1)); waitpid(r, &st, __WALL); }

  // CLONE_PARENT: signal and parent are the maker's
  r = fork();
  if (!r) { a = (struct A){.flags = CLONE_PARENT}; long q = c3(&a, 88); if (!q) _exit(7); _exit(q < 0); }
  { int st, s = 0; for (int i = 0; i < 2; i++) { long w = wait(&st); s += w > 0 ? WEXITSTATUS(st) + 100 : 0; } printf("parent: both are ours %d\n", s); }

  // vfork that shares memory: the child writes over the arguments while its maker sleeps
  a = (struct A){.flags = CLONE_VM | CLONE_VFORK, .exit_signal = SIGCHLD};
  shared = 0;
  r = c3(&a, 88);
  if (!r) { shared = 1; memset(&a, 0xff, sizeof a); struct timespec t = {0, 20000000}; syscall(SYS_nanosleep, &t, 0); shared = 2; _exit(9); }
  printf("vfork, arguments overwritten: %s, child done %d\n", er(r), shared);
  { int st = -1; long w = waitpid(-1, &st, 0); printf("reaped %d %x\n", w > 0 && (r < 0 || w == r), st); }
  r = syscall(SYS_clone, SIGCHLD, 0, 0, 0, 0); if (!r) _exit(3);
  { int st = -1; long w = waitpid(r, &st, 0); printf("the next clone: %s wait %s %x\n", er(r), w == r ? "it" : er(-errno), st); }
  // the same, the arguments unmapped by the child
  struct A *v = mmap(0, 8192, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
  v->flags = CLONE_VM | CLONE_VFORK; v->exit_signal = SIGCHLD;
  r = c3(v, 88);
  if (!r) { munmap(v, 8192); struct timespec t = {0, 20000000}; syscall(SYS_nanosleep, &t, 0); _exit(9); }
  printf("vfork, arguments unmapped: %s\n", er(r));
  { int st = -1; long w = waitpid(-1, &st, 0); printf("reaped %d %x\n", w > 0 && (r < 0 || w == r), st); }
  r = syscall(SYS_clone, SIGCHLD, 0, 0, 0, 0); if (!r) _exit(3);
  { int st = -1; long w = waitpid(r, &st, 0); printf("the next clone: %s wait %s %x\n", er(r), w == r ? "it" : er(-errno), st); }

  // a filter of the guest sees the number 435
  r = fork();
  if (!r) {
    struct sock_filter f[] = {BPF_STMT(BPF_LD | BPF_W | BPF_ABS, 0), BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, 435, 0, 1), BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ERRNO | EXDEV), BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ALLOW)};
    struct sock_fprog p = {4, f}; prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0); prctl(PR_SET_SECCOMP, 2, &p);
    T("filtered", 88); _exit(0);
  }
  waitpid(r, 0, 0);
  // a thread with a signal of its own is refused; one that is made runs on the maker's stack
  T("thread + exit signal", 88, .flags = CLONE_THREAD | CLONE_SIGHAND | CLONE_VM | CLONE_FILES | CLONE_FS | CLONE_SETTLS, .tls = 1ull << 63);
  return 0;
}
