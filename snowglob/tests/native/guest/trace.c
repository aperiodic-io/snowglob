// ptrace, step 1 (crates/crystal/src/ptrace.rs): attach, stop, read registers, let go; and who may not. Every line holds on Linux too. test.sh runs it.
// trace: the checks.  trace SECONDS: attach and let go as fast as possible while the traced threads compute, call, fork and end (for snapshots too).
#define _GNU_SOURCE
// DIR: where the copy with the set-user-ID bit is.
#ifndef DIR
#define DIR "/w"
#endif
#include <elf.h>
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <sched.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/prctl.h>
#include <sys/ptrace.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/uio.h>
#include <sys/user.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
static int bad; static const char *now = "";
static void late(int s) { char b[200]; write(1, b, sprintf(b, "FAIL %s: hangs\n", now)); _exit(1); }
#define CHECK(name, c) do { now = name; alarm(20); errno = 0; int all = (c); printf("%s %s\n", all ? "ok  " : "FAIL", name); fflush(stdout); bad += !all; alarm(0); } while (0)
#define MAGIC 0x1122334455667788ul
static long pt(int op, int pid, long a, long d) { return syscall(SYS_ptrace, op, pid, a, d); }
static int fails(long r, int e) { return r == -1 && errno == e; }
static volatile long *shared;  // seen by all processes of the test
static int stopped(int pid, int sig) { int st = 0; return waitpid(pid, &st, __WALL) == pid && WIFSTOPPED(st) && WSTOPSIG(st) == sig; }
static int attach(int pid) { return pt(PTRACE_ATTACH, pid, 0, 0) == 0 && stopped(pid, SIGSTOP); }
static int end(int pid) { int st = 0; kill(pid, SIGKILL); while (waitpid(pid, &st, 0) == pid && !WIFSIGNALED(st) && !WIFEXITED(st)); return st; }
static int state(int pid, char *key, char *out) { char p[64], b[256]; sprintf(p, "/proc/%d/status", pid); FILE *f = fopen(p, "r"); int ok = 0; if (!f) return 0;
  while (fgets(b, sizeof b, f)) if (!strncmp(b, key, strlen(key))) { sscanf(b + strlen(key), " %s", out); ok = 1; } fclose(f); return ok; }
static int is(int pid, char c) { char s[64] = ""; for (int i = 0; i < 300; i++) { if (state(pid, "State:", s) && *s == c) return 1; usleep(5000); } return 0; }
static int moves(void) { long v = shared[0]; for (int i = 0; i < 400; i++) { if (shared[0] != v) return 1; usleep(5000); } return 0; }
static int stands(void) { usleep(20000); long v = shared[0]; usleep(60000); return shared[0] == v; }
static int as(int uid, int (*f)(int), int arg) { int st, p = fork(); if (!p) { signal(SIGALRM, SIG_DFL); alarm(10); if (setgid(uid) || setuid(uid)) _exit(99); prctl(PR_SET_DUMPABLE, 1); _exit(f(arg)); } waitpid(p, &st, 0); return WIFEXITED(st) ? WEXITSTATUS(st) : 200 + WTERMSIG(st); }
static void count(void) { for (;;) shared[0]++; }
static int counter(void) { int p = fork(); if (!p) count(); moves(); return p; }

static int registers(void) {
  int p = fork();
  if (!p) asm volatile("movq %0,%%rbx; movq %%rbx,%%r12; notq %%r12; movq %%rbx,%%xmm9; movq %%rbx,%%r15; 1: incq (%1); jmp 1b" :: "r"(MAGIC), "r"(shared) : "rbx", "r12", "r15", "xmm9");
  moves(); struct user_regs_struct r = {0}, q = {0}; struct user_fpregs_struct f; static unsigned long x[4096];
  int ok = attach(p) && stands() && !pt(PTRACE_GETREGS, p, 0, (long)&r) && r.rbx == MAGIC && r.r12 == ~MAGIC && r.r15 == MAGIC && r.cs == 0x33 && r.orig_rax == -1ul && r.rip - (unsigned long)registers < 4096 && r.fs_base == ({ unsigned long b; asm("mov %%fs:0,%0" : "=r"(b)); b; });
  struct iovec v = {&q, sizeof q}; ok &= !pt(PTRACE_GETREGSET, p, NT_PRSTATUS, (long)&v) && v.iov_len == sizeof q && !memcmp(&q, &r, sizeof q);
  v = (struct iovec){&q, 7}; ok &= fails(pt(PTRACE_GETREGSET, p, NT_PRSTATUS, (long)&v), EINVAL);
  v = (struct iovec){x, sizeof x}; ok &= !pt(PTRACE_GETREGSET, p, NT_X86_XSTATE, (long)&v) && v.iov_len >= 576 && v.iov_len < sizeof x && x[(160 + 9 * 16) / 8] == MAGIC && (x[464 / 8] & 3) == 3;
  ok &= !pt(PTRACE_GETFPREGS, p, 0, (long)&f) && !memcmp(&f.xmm_space[36], &(long){MAGIC}, 8);
  ok &= fails(pt(PTRACE_GETREGS, p, 0, 8), EFAULT) && !pt(PTRACE_DETACH, p, 0, 0) && moves(); end(p); return ok;
}
static int blocked_call(void) {
  int a[2], b[2]; pipe(a); pipe(b); int p = fork(); char c = 0;
  if (!p) { char x; int n = read(a[0], &x, 1); x = n == 1 ? x + 1 : '!'; write(b[1], &x, 1); struct timespec t = {0, 300000000}, s, e; clock_gettime(CLOCK_MONOTONIC, &s); n = nanosleep(&t, 0); clock_gettime(CLOCK_MONOTONIC, &e);
    long ms = (e.tv_sec - s.tv_sec) * 1000 + (e.tv_nsec - s.tv_nsec) / 1000000; _exit(n || ms < 299 || ms > 900 ? 1 : 0); }
  usleep(30000); struct user_regs_struct r; int st, ok = attach(p) && !pt(PTRACE_GETREGS, p, 0, (long)&r) && r.orig_rax == SYS_read && r.rdi == a[0] && (long)r.rax < 0 && !pt(PTRACE_DETACH, p, 0, 0);
  usleep(20000); write(a[1], "a", 1); ok &= read(b[0], &c, 1) == 1 && c == 'b'; usleep(50000); ok &= attach(p) && !pt(PTRACE_DETACH, p, 0, 0); return ok & (waitpid(p, &st, 0) == p && st == 0);
}
static int woken_while_standing(void) {  // the futex it waits for is woken: its registers must not change under the tracer
  volatile int *f = (int *)(shared + 30); *f = 0; shared[31] = 0; int p = fork(), st; if (!p) { long n = syscall(SYS_futex, f, 0 /* WAIT */, 0, 0, 0, 0); shared[31] = 1; _exit(n == 0 ? 7 : 1); }
  usleep(50000); struct user_regs_struct a, b; int ok = attach(p) && !pt(PTRACE_GETREGS, p, 0, (long)&a) && syscall(SYS_futex, f, 1 /* WAKE */, 1, 0, 0, 0) <= 1; *f = 1; usleep(30000);
  ok &= !pt(PTRACE_GETREGS, p, 0, (long)&b) && !memcmp(&a, &b, sizeof a) && a.orig_rax == SYS_futex && !shared[31] && !pt(PTRACE_DETACH, p, 0, 0); return ok & (waitpid(p, &st, 0) == p && WIFEXITED(st));
}
static void got(int s) { shared[1]++; }
static int signals(void) {
  shared[1] = 0; int p = fork(); if (!p) { signal(SIGUSR1, got); signal(SIGUSR2, got); signal(SIGHUP, SIG_IGN); count(); } moves(); usleep(20000); int ok = attach(p) && !pt(PTRACE_CONT, p, 0, 0) && moves();
  kill(p, SIGUSR1); ok &= stopped(p, SIGUSR1) && shared[1] == 0 && !pt(PTRACE_CONT, p, 0, SIGUSR1) && moves() && shared[1] == 1;  // passed on
  kill(p, SIGUSR1); ok &= stopped(p, SIGUSR1) && !pt(PTRACE_CONT, p, 0, 0) && moves() && shared[1] == 1;                             // kept
  kill(p, SIGHUP); ok &= stopped(p, SIGHUP) && !pt(PTRACE_CONT, p, 0, SIGUSR2) && moves() && shared[1] == 2;                       // another one instead of one it ignores
  siginfo_t i = {0}; kill(p, SIGUSR1); ok &= !waitid(P_PID, p, &i, WSTOPPED | WNOWAIT) && i.si_code == CLD_TRAPPED && i.si_status == SIGUSR1 && i.si_pid == p && stopped(p, SIGUSR1) && waitpid(p, 0, __WALL | WNOHANG) == 0;
  ok &= fails(pt(PTRACE_CONT, p, 0, 65), EIO) && !pt(PTRACE_DETACH, p, 0, SIGUSR1) && moves() && shared[1] == 3; end(p); return ok;
}
static void *spin(void *a) { for (;;) shared[8 + (long)a]++; }
static int all_threads(void) {
  int p = fork(); if (!p) { pthread_t t; for (long i = 0; i < 5; i++) pthread_create(&t, 0, i < 3 ? spin : (void *)pause, (void *)i); shared[2] = 1; count(); }
  int t[16], n = 0, ok = 1; char d[64]; while (!shared[2]) usleep(1000); usleep(50000); for (int i = p; i < p + 40; i++) { sprintf(d, "/proc/%d/task/%d", p, i); if (!access(d, F_OK) && n < 16) t[n++] = i; }
  ok &= n == 6; for (int i = 0; i < n; i++) ok &= !pt(PTRACE_ATTACH, t[i], 0, 0); for (int i = 0; i < n; i++) ok &= stopped(t[i], SIGSTOP);
  long v[4]; usleep(10000); memcpy(v, (void *)(shared + 8), 24); ok &= stands() && !memcmp(v, (void *)(shared + 8), 24);
  for (int i = 0; i < n; i++) ok &= !pt(PTRACE_DETACH, t[i], 0, 0); ok &= moves(); usleep(100000); for (int i = 0; i < 3; i++) ok &= shared[8 + i] != v[i]; shared[2] = 0; end(p); return ok;
}
static int try(int pid) { long r = pt(PTRACE_ATTACH, pid, 0, 0); return r == 0 ? 0 : errno == EPERM ? 1 : errno == ESRCH ? 3 : 2; }
static int go_uid(int u) { int p = fork(); if (!p) { if (setgid(u) || setuid(u)) _exit(1); prctl(PR_SET_DUMPABLE, 1); count(); } usleep(30000); moves(); return p; }
static int strangers(void) {  // attack: other users
  int mine = go_uid(1000), p[4] = {go_uid(1001), counter()}; int ok = as(1000, try, mine) == 0;
  if (!(p[2] = fork())) { setresgid(1000, 1000, 1000); setresuid(1000, 1000, 1001); prctl(PR_SET_DUMPABLE, 1); count(); }     // could still become 1001 again
  if (!(p[3] = fork())) { setresgid(1000, 1000, 1000); setresuid(1000, 1000, 1000); prctl(PR_SET_DUMPABLE, 0); count(); } usleep(50000);  // does not want to be looked at
  for (int i = 0; i < 4; i++) { ok &= as(1000, try, p[i]) == 1; ok &= !is(p[i], 'T') || !printf("%d stopped\n", i); end(p[i]); } end(mine); return ok;
}
static int no_right(int p) { struct user_regs_struct r; for (int op = 0; op < 40; op++) if (op && op != PTRACE_ATTACH && op != PTRACE_TRACEME && !fails(pt(op, p, 0, (long)&r), ESRCH) && errno != EPERM) return 0;
  return fails(pt(PTRACE_GETREGS, p, 0, (long)&r), ESRCH) || errno == EPERM; }
static void *self_try(void *a) { *(int *)a = fails(pt(PTRACE_ATTACH, getpid(), 0, 0), EPERM); return 0; }
static void *not_tracer(void *a) { struct user_regs_struct r; return (void *)(long)(fails(pt(PTRACE_GETREGS, (long)a, 0, (long)&r), ESRCH) && fails(pt(PTRACE_DETACH, (long)a, 0, 0), ESRCH)); }
static int not_mine(void) {  // requests without having attached, from another thread, a second tracer, one's own process, nobody
  int p = counter(), st, own = 0; void *r = 0; pthread_t t; struct user_regs_struct g; int ok = no_right(p) && moves() && fails(pt(PTRACE_ATTACH, 32000, 0, 0), ESRCH) && fails(pt(PTRACE_ATTACH, getpid(), 0, 0), EPERM);
  pthread_create(&t, 0, self_try, &own); pthread_join(t, 0); ok &= own; ok &= attach(p); pthread_create(&t, 0, not_tracer, (void *)(long)p); pthread_join(t, &r); ok &= r != 0;
  int q = fork(); if (!q) _exit(try(p) == 1 && no_right(p) ? 0 : 1); waitpid(q, &st, 0); ok &= st == 0 && stands();
  ok &= !pt(PTRACE_CONT, p, 0, 0) && moves() && fails(pt(PTRACE_GETREGS, p, 0, (long)&g), ESRCH) && fails(pt(PTRACE_DETACH, p, 0, 0), ESRCH); end(p); return ok & fails(pt(PTRACE_ATTACH, p, 0, 0), ESRCH);
}
static int hold_exec(int pid) {  // stay the tracer while it starts the set-user-ID program
  if (!attach(pid) || pt(PTRACE_CONT, pid, 0, 0)) return 1; shared[3] = 1; if (!stopped(pid, SIGTRAP)) return 2; struct user_regs_struct r; if (pt(PTRACE_GETREGS, pid, 0, (long)&r)) return 3; if (pt(PTRACE_CONT, pid, 0, 0)) return 4; usleep(150000); return 0;
}
static int setuid_program(int traced) {  // attack: get root's rights in a process one traces
  shared[3] = 0; int p = fork(), st; if (!p) { if (setgid(1000) || setuid(1000)) _exit(9); prctl(PR_SET_DUMPABLE, 1); while (!shared[3]) usleep(1000); execl(DIR "/trace-suid", "trace-suid", "euid", NULL); _exit(8); }
  usleep(30000); int r = 0; if (traced) r = as(1000, hold_exec, p); else shared[3] = 1; waitpid(p, &st, 0); return r == 0 && WIFEXITED(st) ? WEXITSTATUS(st) : -1;
}
static int tracer_dies(void) {
  int p = counter(), q = fork(); if (!q) { attach(p); pause(); } int ok = is(p, 't') && stands(); end(q); ok &= moves();  // the signal it stood still for is forgotten
  shared[1] = 0; q = fork(); if (!q) { attach(p); pt(PTRACE_CONT, p, 0, 0); shared[5] = 1; pause(); } while (!shared[5]) usleep(1000); shared[5] = 0; ok &= moves(); end(q); ok &= moves() && !kill(p, 0);  // running: goes on
  ok &= attach(p); q = 0; struct user_regs_struct r; ok &= !pt(PTRACE_GETREGS, p, 0, (long)&r) && !pt(PTRACE_DETACH, p, 0, 0) && moves(); end(p); return ok;                        // free for the next
}
static void *tr(void *a) { *(long *)a = attach(shared[6]); return 0; }
static int tracer_thread_ends(void) { int p = counter(); long ok = 0; shared[6] = p; pthread_t t; pthread_create(&t, 0, tr, &ok); pthread_join(t, 0); ok &= moves(); end(p); return ok; }
static int killed(void) { int p = counter(), st = 0, ok = attach(p); kill(p, SIGKILL); ok &= waitpid(p, &st, __WALL) == p && WIFSIGNALED(st) && WTERMSIG(st) == SIGKILL; p = counter(); ok &= attach(p); pt(PTRACE_KILL, p, 0, 0); return ok & (waitpid(p, &st, 0) == p && WIFSIGNALED(st)); }
static int was_stopped(void) { int p = counter(), st; kill(p, SIGSTOP); waitpid(p, &st, WUNTRACED); int ok = attach(p) && !pt(PTRACE_DETACH, p, 0, 0); ok &= is(p, 'T') && stands(); kill(p, SIGCONT); ok &= moves();
  kill(p, SIGSTOP); waitpid(p, &st, WUNTRACED); ok &= attach(p); kill(p, SIGCONT); ok &= stands() && !pt(PTRACE_DETACH, p, 0, 0) && moves(); end(p); return ok; }  // SIGCONT does not free it from its tracer
static int continued_threads(void) {  // SIGCONT goes to one thread; the others must not run for it either
  int p = fork(), st, ok = 1; if (!p) { pthread_t t; for (long i = 0; i < 3; i++) pthread_create(&t, 0, spin, (void *)i); shared[2] = 1; count(); } while (!shared[2]) usleep(1000); shared[2] = 0; usleep(50000); kill(p, SIGSTOP); waitpid(p, &st, WUNTRACED);
  for (int i = 0; i < 4; i++) ok &= attach(p + i); long v[3]; memcpy(v, (void *)(shared + 8), 24); kill(p, SIGCONT); ok &= stands() && !memcmp(v, (void *)(shared + 8), 24); for (int i = 0; i < 4; i++) ok &= !pt(PTRACE_DETACH, p + i, 0, 0);
  ok &= moves(); usleep(50000); for (int i = 0; i < 3; i++) ok &= shared[8 + i] != v[i]; end(p); return ok;
}
static int resumed_from_stop(void) {  // stopped by itself before anybody attached: its tracer lets it go on, and it does
  int p = counter(), st; kill(p, SIGSTOP); waitpid(p, &st, WUNTRACED); int ok = attach(p) && stands() && !pt(PTRACE_CONT, p, 0, 0) && stopped(p, SIGSTOP) && stands() && !pt(PTRACE_CONT, p, 0, 0) && moves();  // first the signal of the attach
  kill(p, SIGSTOP); ok &= stopped(p, SIGSTOP) && stands() && !pt(PTRACE_CONT, p, 0, SIGSTOP) && stopped(p, SIGSTOP) && stands();  // the signal passed on: stopped again
  ok &= !pt(PTRACE_CONT, p, 0, 0) && moves(); end(p); return ok;
}
static int resumed_alone(void) {  // only the thread that its tracer lets go: the others of a stopped process stay stopped
  int p = fork(), st; if (!p) { pthread_t t; for (long i = 0; i < 3; i++) pthread_create(&t, 0, spin, (void *)i); shared[2] = 1; count(); } while (!shared[2]) usleep(1000); shared[2] = 0; usleep(50000); kill(p, SIGSTOP); waitpid(p, &st, WUNTRACED);
  int ok = attach(p); long v[3]; memcpy(v, (void *)(shared + 8), 24); ok &= !pt(PTRACE_CONT, p, 0, 0) && stopped(p, SIGSTOP) && !pt(PTRACE_CONT, p, 0, 0) && moves(); usleep(50000); ok &= !memcmp(v, (void *)(shared + 8), 24); end(p); return ok;
}
static int others_hear(void) {  // a signal of the process goes to a thread that can take it, not to one that stands still
  shared[1] = 0; int p = fork(); if (!p) { signal(SIGUSR1, got); pthread_t t; for (long i = 0; i < 2; i++) pthread_create(&t, 0, spin, (void *)i); shared[2] = 1; count(); } while (!shared[2]) usleep(1000); shared[2] = 0; moves();
  int ok = attach(p); kill(p, SIGUSR1); for (int i = 0; i < 200 && !shared[1]; i++) usleep(5000); ok &= shared[1] == 1 && stands() && !pt(PTRACE_DETACH, p, 0, 0) && moves() && shared[1] == 1; end(p); return ok;
}
static int shown(void) { int p = counter(); char s[64] = "", me[16]; sprintf(me, "%d", getpid()); int ok = state(p, "TracerPid:", s) && !strcmp(s, "0") && attach(p) && state(p, "TracerPid:", s) && !strcmp(s, me) && is(p, 't') && !pt(PTRACE_DETACH, p, 0, 0) && state(p, "TracerPid:", s) && !strcmp(s, "0"); end(p); return ok; }
static int shares_memory(void *a) { int p = *(int *)a; return !(attach(p) && !pt(PTRACE_DETACH, p, 0, 0)); }
static int leak_checker(void) {  // as LeakSanitizer does it: a clone that shares the memory of its parent stops it
  static char stack[65536]; int me = getpid(), st; int p = clone(shares_memory, stack + sizeof stack, CLONE_VM | CLONE_FS | CLONE_FILES | CLONE_UNTRACED, &me); return p > 0 && waitpid(p, &st, __WALL) == p && st == 0;
}

static volatile long wrong; static __thread volatile long sum;
static void *work(void *a) {  // registers and memory of its own that must survive being stopped anywhere
  for (long n = 0;; n++) { unsigned long x = 0, y = MAGIC * (n + 1); asm volatile("movq %1,%%xmm7; mov $20000,%%ecx; 1: add %1,%0; dec %%ecx; jnz 1b; movq %%xmm7,%%rax; sub %1,%%rax; add %%rax,%0" : "+r"(x) : "r"(y) : "rax", "ecx", "xmm7", "cc"); sum = getppid();
    if (x != y * 20000 || sum != getppid()) shared[20]++; shared[21]++; if ((long)a == 1 && n % 50 == 0) { int k = fork(), st; if (!k) _exit(3); if (waitpid(k, &st, 0) != k || WEXITSTATUS(st) != 3) shared[20]++; } if ((long)a == 2 && n % 20 == 0) usleep(100); if ((long)a == 3 && n > 30) return 0; }
}
static void *again(void *a) { for (;;) { pthread_t t; pthread_create(&t, 0, work, (void *)3); pthread_join(t, 0); } }
static int busy(int secs) {
  int p = fork(); if (!p) { pthread_t t; pthread_create(&t, 0, work, (void *)1); pthread_create(&t, 0, work, (void *)2); pthread_create(&t, 0, again, 0); work(0); }
  long n = 0, gone = 0, odd = 0, o[4] = {0}; time_t until = time(0) + secs; usleep(50000);
  while (time(0) < until) for (int i = p; i < p + 5; i++) {
    int tid = i; if (i == p + 4) tid = p + 4 + n % 60; struct user_regs_struct r, q; if (pt(PTRACE_ATTACH, tid, 0, 0)) { gone++; if (errno != ESRCH && errno != EPERM) o[0]++; continue; } int st, w;
    while ((w = waitpid(tid, &st, __WALL)) == tid && WIFSTOPPED(st) && WSTOPSIG(st) != SIGSTOP) pt(PTRACE_CONT, tid, 0, WSTOPSIG(st)); if (w != tid || !WIFSTOPPED(st)) { gone++; continue; }
    if (pt(PTRACE_GETREGS, tid, 0, (long)&r)) o[1]++; if (n % 16 == 0) usleep(300); if (pt(PTRACE_GETREGS, tid, 0, (long)&q) || memcmp(&r, &q, sizeof r)) o[2]++; if (pt(PTRACE_DETACH, tid, 0, 0)) o[3]++; n++; }
  odd = o[0] + o[1] + o[2] + o[3]; if (odd) printf("attach %ld, registers %ld, changed %ld, detach %ld\n", o[0], o[1], o[2], o[3]);
  long v = shared[21]; usleep(300000); int ok = shared[21] > v && !shared[20] && !odd && n > 50; end(p); printf("%s busy: %ld stops, %ld misses, %ld odd, %ld wrong, %ld blocks\n", ok ? "ok" : "WRONG", n, gone, odd, shared[20], shared[21]); return !ok;
}
int main(int c, char **v) {
  if (c > 1 && !strcmp(v[1], "euid")) return geteuid() == 0 ? 50 : 60; signal(SIGALRM, late);
  shared = mmap(0, 4096, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS, -1, 0); if (c > 1) return busy(atoi(v[1]));
  CHECK("registers of a computing thread", registers()); CHECK("a blocked call goes on", blocked_call()); CHECK("woken while it stands", woken_while_standing()); CHECK("signals: passed on, kept, replaced", signals()); CHECK("all threads of a process", all_threads());
  CHECK("a clone that shares the memory stops its parent", leak_checker()); CHECK("others hear a signal while one stands", others_hear()); CHECK("a process that was stopped before, and SIGCONT", was_stopped()); CHECK("SIGCONT for threads that stand", continued_threads()); CHECK("resumed by its tracer out of a stop", resumed_from_stop()); CHECK("one thread of a stopped process resumed alone", resumed_alone()); CHECK("/proc says who traces", shown());
  CHECK("another user's process: refused", strangers()); CHECK("without attaching, twice, oneself: refused", not_mine()); CHECK("set-user-ID program alone: root", setuid_program(0) == 50); CHECK("set-user-ID program under a tracer: not root", setuid_program(1) == 60);
  CHECK("the tracer dies", tracer_dies()); CHECK("the tracing thread ends", tracer_thread_ends()); CHECK("killed while it stands", killed()); return bad != 0;
}
