// ptrace, step 2 (crates/crystal/src/ptrace.rs): what strace needs. Every check holds on Linux too. test.sh runs it.
// calls: the checks.  calls ours: what only we promise.  calls busy SECONDS: tracers that count every call of programs that fork, make threads and end, and are killed.
#define _GNU_SOURCE
// DIR: where the copy with the set-user-ID bit is.
#ifndef DIR
#define DIR "/w"
#endif
#include <errno.h>
#include <fcntl.h>
#include <linux/filter.h>
#include <linux/ptrace.h>
#include <linux/seccomp.h>
#include <poll.h>
#include <pthread.h>
#include <sched.h>
#include <signal.h>
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/prctl.h>
#include <sys/syscall.h>
#include <sys/uio.h>
#include <sys/user.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
static int bad; static const char *now = "";
static void late(int s) { char b[200]; write(1, b, sprintf(b, "FAIL %s: hangs\n", now)); _exit(1); }
#define CHECK(name, c) do { now = name; alarm(25); errno = 0; int all = (c); printf("%s %s\n", all ? "ok  " : "FAIL", name); fflush(stdout); bad += !all; alarm(0); } while (0)
#define NEED(c) do { if (!(c)) { printf("  line %d: %s (errno %d)\n", __LINE__, #c, errno); return 0; } } while (0)
static volatile long *shared;
static long pt(int op, int pid, long a, long d) { return syscall(SYS_ptrace, op, pid, a, d); }
static int fails(long r, int e) { return r == -1 && errno == e; }
static struct ptrace_syscall_info info;
static long ask(int pid) { memset(&info, 0, sizeof info); return pt(PTRACE_GET_SYSCALL_INFO, pid, sizeof info, (long)&info); }
static unsigned long msg(int pid) { unsigned long m = -1; pt(PTRACE_GETEVENTMSG, pid, 0, (long)&m); return m; }
static int next(int pid) { int st = -1; return waitpid(pid, &st, __WALL) == pid ? st : -1; }   // status of the next stop
static int go(int pid, int sig) { return pt(PTRACE_SYSCALL, pid, 0, sig) ? -1 : next(pid); }
#define SYS 0x857f
#define EV(e) (SIGTRAP << 8 | (e) << 16 | 0x7f)
#define GROUP(s) ((s) << 8 | 128 << 16 | 0x7f)
#define SIG(s) ((s) << 8 | 0x7f)
static int into(int pid, int nr) { return go(pid, 0) == SYS && ask(pid) == 80 && info.op == 1 && info.entry.nr == nr; }
static int outof(int pid, long v) { return go(pid, 0) == SYS && ask(pid) == 33 && info.op == 2 && info.exit.rval == v && info.exit.is_error == (v < 0 && v > -4096); }
static void end(int p) { int st; kill(p, SIGKILL); while (waitpid(p, &st, __WALL) == p && !WIFSIGNALED(st) && !WIFEXITED(st)) pt(PTRACE_CONT, p, 0, 0); }
static int start(void (*f)(void), long opts) { int p = fork(); if (!p) { pt(PTRACE_TRACEME, 0, 0, 0); raise(SIGSTOP); f(); _exit(0); } if (next(p) != SIG(SIGSTOP) || pt(PTRACE_SETOPTIONS, p, 0, opts)) return -1; return p; }
static int fd[2], fe[2];

static void two_calls(void) { syscall(SYS_lseek, 77, 5, 1, 4, 5, 6); syscall(SYS_getppid); syscall(SYS_exit_group, 7); }
static int plain(void) {
  int p = start(two_calls, PTRACE_O_TRACESYSGOOD); NEED(p > 0); NEED(ask(p) == 24 && info.op == 0 && info.arch == 0xc000003e);
  NEED(into(p, SYS_lseek)); NEED(info.entry.args[0] == 77 && info.entry.args[1] == 5 && info.entry.args[3] == 4 && info.entry.args[5] == 6); NEED(msg(p) == 1);
  struct user_regs_struct r; NEED(!pt(PTRACE_GETREGS, p, 0, (long)&r) && r.orig_rax == SYS_lseek && (long)r.rax == -ENOSYS && r.rip == info.instruction_pointer && r.rsp == info.stack_pointer);
  siginfo_t s; NEED(!pt(PTRACE_GETSIGINFO, p, 0, (long)&s) && s.si_signo == SIGTRAP && s.si_code == (SIGTRAP | 0x80) && s.si_pid == p);
  NEED(outof(p, -EBADF)); NEED(msg(p) == 2); NEED(!pt(PTRACE_GETREGS, p, 0, (long)&r) && r.orig_rax == SYS_lseek && (long)r.rax == -EBADF);
  NEED(into(p, SYS_getppid)); NEED(outof(p, getpid())); NEED(into(p, SYS_exit_group) && info.entry.args[0] == 7); NEED(go(p, 0) == 7 << 8); return 1;
}
static void reads(void) { char b[64]; struct { long x[18]; } s; for (int i = 0; i < 50; i++) { int f = open("/etc/passwd", O_RDONLY); syscall(SYS_fstat, f, &s); read(f, b, 64); lseek(f, 0, 0); close(f); } }
static int nothing_missing(void) {  // also the calls that are answered in advance
  int p = start(reads, PTRACE_O_TRACESYSGOOD), st, n[400] = {0}; NEED(p > 0); while ((st = go(p, 0)) == SYS) if (ask(p) == 80 && info.entry.nr < 400) n[info.entry.nr]++;
  if (n[SYS_openat] != 50 || n[SYS_fstat] != 50 || n[SYS_read] != 50 || n[SYS_lseek] != 50 || n[SYS_close] != 50) printf("  open %d fstat %d read %d lseek %d close %d\n", n[SYS_openat], n[SYS_fstat], n[SYS_read], n[SYS_lseek], n[SYS_close]);
  return st == 0 && n[SYS_openat] == 50 && n[SYS_fstat] == 50 && n[SYS_read] == 50 && n[SYS_lseek] == 50 && n[SYS_close] == 50;
}
static void handler(int s) { shared[1]++; }
static int interrupted(void) {  // INTERRUPT ends a blocked call for the tracer, not for the program
  pipe(fd); int p = fork(); if (!p) { char c = 0; long n = read(fd[0], &c, 1); _exit(n == 1 && c == 'x' ? 9 : 1); } usleep(50000);
  NEED(!pt(PTRACE_SEIZE, p, 0, PTRACE_O_TRACESYSGOOD)); int st; NEED(waitpid(p, &st, WNOHANG | __WALL) == 0); NEED(fails(pt(PTRACE_CONT, p, 0, 0), ESRCH));
  NEED(!pt(PTRACE_INTERRUPT, p, 0, 0)); NEED(next(p) == GROUP(SIGTRAP)); siginfo_t s; NEED(!pt(PTRACE_GETSIGINFO, p, 0, (long)&s) && s.si_code == (128 << 8 | SIGTRAP));
  NEED(into(p, SYS_read)); NEED(!pt(PTRACE_SYSCALL, p, 0, 0)); usleep(50000); NEED(waitpid(p, &st, WNOHANG | __WALL) == 0);
  NEED(!pt(PTRACE_INTERRUPT, p, 0, 0)); NEED(next(p) == SYS && ask(p) == 33 && info.exit.rval == -512); NEED(into(p, SYS_read));   // that stop was the interruption
  NEED(!pt(PTRACE_SYSCALL, p, 0, 0)); write(fd[1], "x", 1); NEED(next(p) == SYS && ask(p) == 33 && info.exit.rval == 1); NEED(into(p, SYS_exit_group)); return go(p, 0) == 9 << 8;
}
static void sleeps(void) { signal(SIGUSR1, handler); struct timespec t = {5}; shared[2] = 1; long r = syscall(SYS_nanosleep, &t, &t); _exit(r == -1 && errno == EINTR && t.tv_sec == 4 && shared[1] == 1 ? 8 : 1); }
static int handler_runs(void) {
  shared[1] = shared[2] = 0; int p = start(sleeps, PTRACE_O_TRACESYSGOOD); NEED(p > 0); do NEED(go(p, 0) == SYS); while (ask(p) != 80 || info.entry.nr != SYS_nanosleep);
  NEED(!pt(PTRACE_SYSCALL, p, 0, 0)); usleep(30000); kill(p, SIGUSR1); NEED(next(p) == SYS && ask(p) == 33 && info.exit.rval == -516); NEED(go(p, 0) == SIG(SIGUSR1)); siginfo_t s; NEED(!pt(PTRACE_GETSIGINFO, p, 0, (long)&s) && s.si_pid == getpid() && s.si_code == SI_USER);
  NEED(go(p, SIGUSR1) == SYS && ask(p) == 80 && info.entry.nr == SYS_rt_sigreturn); NEED(outof(p, -EINTR)); NEED(into(p, SYS_exit_group)); NEED(go(p, 0) == 8 << 8);
  shared[1] = 0; p = start(sleeps, PTRACE_O_TRACESYSGOOD); do NEED(go(p, 0) == SYS); while (ask(p) != 80 || info.entry.nr != SYS_nanosleep);   // the signal is kept back: the sleep goes on under another name
  NEED(!pt(PTRACE_SYSCALL, p, 0, 0)); usleep(30000); kill(p, SIGUSR1); NEED(next(p) == SYS && ask(p) == 33); NEED(go(p, 0) == SIG(SIGUSR1)); NEED(into(p, SYS_restart_syscall)); end(p); return 1;
}
static void one_write(void) { struct sigaction a = {.sa_handler = handler}; sigaction(SIGUSR1, &a, 0); long r = syscall(SYS_write, fd[1], "abcd", 4); _exit(r == 4 && shared[1] == 1 ? 6 : 1); }
static int not_eaten(void) {  // a signal that comes while a call was told and not begun: the call happens, once
  pipe(fd); shared[1] = 0; int p = start(one_write, PTRACE_O_TRACESYSGOOD); do NEED(go(p, 0) == SYS); while (ask(p) != 80 || info.entry.nr != SYS_write);
  kill(p, SIGUSR1); NEED(outof(p, 4)); NEED(go(p, 0) == SIG(SIGUSR1)); int st = go(p, SIGUSR1); while (st == SYS) st = go(p, 0); NEED(st == 6 << 8); char b[9]; NEED(read(fd[0], b, 9) == 4);
  p = start(one_write, PTRACE_O_TRACESYSGOOD); shared[1] = 0; do NEED(go(p, 0) == SYS); while (ask(p) != 80 || info.entry.nr != SYS_write);   // let go there, with a signal
  NEED(!pt(PTRACE_DETACH, p, 0, SIGUSR1)); NEED(next(p) == 6 << 8); NEED(read(fd[0], b, 9) == 4); return 1;
}
#define ALL (PTRACE_O_TRACESYSGOOD | PTRACE_O_TRACEFORK | PTRACE_O_TRACEVFORK | PTRACE_O_TRACECLONE | PTRACE_O_TRACEEXEC | PTRACE_O_TRACEEXIT | PTRACE_O_TRACEVFORKDONE)
static void forks(void) { int k = fork(), st; if (!k) _exit(3); waitpid(k, &st, 0); k = syscall(SYS_vfork); if (!k) syscall(SYS_exit, 4); execl("/bin/sh", "sh", "-c", "exit 5", (char *)0); }
static int until(int p, int want) { int st; do { if (pt(PTRACE_CONT, p, 0, 0)) return -1; st = next(p); } while (st == SIG(SIGCHLD)); if (st != want) printf("  %x instead of %x\n", st, want); return st == want; }
static int events(void) {
  int p = start(forks, ALL); NEED(p > 0); NEED(until(p, EV(1))); int k = msg(p); NEED(k > 0 && next(k) == SIG(SIGSTOP)); NEED(until(k, EV(6))); NEED(msg(k) == 3 << 8); NEED(until(k, 3 << 8));   // its status goes to us and to its parent
  NEED(until(p, EV(2))); int v = msg(p); NEED(v > 0 && next(v) == SIG(SIGSTOP)); pt(PTRACE_CONT, p, 0, 0); int st; usleep(20000); NEED(waitpid(p, &st, WNOHANG | __WALL) == 0); NEED(until(v, EV(6)) && until(v, 4 << 8));
  while ((st = next(p)) == SIG(SIGCHLD)) pt(PTRACE_CONT, p, 0, 0); NEED(st == EV(5) && msg(p) == v); NEED(until(p, EV(4)) && msg(p) == p); NEED(until(p, EV(6)) && msg(p) == 5 << 8); return until(p, 5 << 8);
}
static void *thread(void *a) { syscall(SYS_getppid); syscall(SYS_exit, 2); return 0; }
static void threads(void) { pthread_t t; pthread_create(&t, 0, thread, 0); pthread_join(t, 0); usleep(100000); _exit(1); }
static int thread_ends(void) {  // the end of a thread is told, though it is nobody's child
  int p = start(threads, ALL & ~PTRACE_O_TRACEEXIT); NEED(p > 0); NEED(until(p, EV(3))); int t = msg(p); NEED(t > 0 && next(t) == SIG(SIGSTOP)); pt(PTRACE_CONT, p, 0, 0); NEED(until(t, 2 << 8)); int st; NEED(fails(waitpid(t, &st, __WALL), ECHILD)); return next(p) == 1 << 8;
}
static void *execs(void *a) { usleep(10000); execl("/bin/sh", "sh", "-c", "exit 5", (char *)0); return 0; }
static void thread_execs(void) { pthread_t t; pthread_create(&t, 0, execs, 0); for (;;) pause(); }
static int new_number(void) {  // a thread that execs takes the number of its process
  int p = start(thread_execs, ALL & ~PTRACE_O_TRACEEXIT); NEED(p > 0); NEED(until(p, EV(3))); int t = msg(p); NEED(next(t) == SIG(SIGSTOP)); pt(PTRACE_CONT, p, 0, 0); NEED(!pt(PTRACE_CONT, t, 0, 0)); NEED(next(p) == EV(4) && msg(p) == t); NEED(fails(pt(PTRACE_CONT, t, 0, 0), ESRCH)); return until(p, 5 << 8);
}
static void counts(void) { for (;;) shared[0]++; }
static int moves(void) { long v = shared[0]; for (int i = 0; i < 400; i++) { if (shared[0] != v) return 1; usleep(5000); } return 0; }
static int stands(void) { usleep(20000); long v = shared[0]; usleep(60000); return shared[0] == v; }
static int listens(void) {
  int st, p = fork(); if (!p) { setpgid(0, 0); counts(); } moves(); NEED(fails(pt(PTRACE_SEIZE, p, 4, 0), EIO) && fails(pt(PTRACE_SEIZE, p, 0, 1 << 25), EIO)); NEED(!pt(PTRACE_SEIZE, p, 0, PTRACE_O_TRACESYSGOOD)); NEED(moves()); NEED(fails(pt(PTRACE_LISTEN, p, 0, 0), ESRCH));
  kill(p, SIGTSTP); NEED(next(p) == SIG(SIGTSTP)); NEED(fails(pt(PTRACE_LISTEN, p, 0, 0), EIO)); NEED(!pt(PTRACE_CONT, p, 0, SIGTSTP)); NEED(next(p) == GROUP(SIGTSTP)); NEED(!pt(PTRACE_LISTEN, p, 0, 0)); NEED(stands()); struct user_regs_struct r; NEED(fails(pt(PTRACE_GETREGS, p, 0, (long)&r), ESRCH) && fails(pt(PTRACE_CONT, p, 0, 0), ESRCH));
  NEED(waitpid(p, &st, WNOHANG | __WALL) == 0); NEED(!pt(PTRACE_INTERRUPT, p, 0, 0) && next(p) == GROUP(SIGTSTP) && !pt(PTRACE_LISTEN, p, 0, 0)); kill(p, SIGCONT); NEED(next(p) == GROUP(SIGTRAP)); NEED(!pt(PTRACE_CONT, p, 0, 0)); NEED(next(p) == SIG(SIGCONT)); NEED(!pt(PTRACE_CONT, p, 0, SIGCONT)); NEED(moves());
  kill(p, SIGSTOP); NEED(next(p) == SIG(SIGSTOP) && !pt(PTRACE_CONT, p, 0, SIGSTOP) && next(p) == GROUP(SIGSTOP) && !pt(PTRACE_LISTEN, p, 0, 0)); kill(p, SIGKILL); return next(p) == SIGKILL;   // killed while it listens
}
static int as_strace_starts(void) {  // SEIZE and INTERRUPT for one that is stopped, SIGCONT, and only then LISTEN
  int p = fork(); if (!p) { raise(SIGSTOP); syscall(SYS_getppid); _exit(4); } int st; NEED(waitpid(p, &st, WUNTRACED) == p); NEED(!pt(PTRACE_SEIZE, p, 0, ALL)); NEED(!pt(PTRACE_INTERRUPT, p, 0, 0)); kill(p, SIGCONT); NEED(next(p) == GROUP(SIGSTOP)); NEED(!pt(PTRACE_LISTEN, p, 0, 0)); NEED(next(p) == GROUP(SIGTRAP));
  NEED(go(p, 0) == SIG(SIGCONT)); st = go(p, SIGCONT); NEED(st == SYS); while (ask(p) != 80 || info.entry.nr != SYS_getppid) NEED(go(p, 0) == SYS); end(p); return 1;
}
static int gone(int p) { for (int i = 0; i < 400; i++) { char b[64], c = 'Z'; sprintf(b, "/proc/%d/stat", p); FILE *f = fopen(b, "r"); if (!f) return 1; fscanf(f, "%*d %*s %c", &c); fclose(f); if (c == 'Z' || c == 'X') return 1; usleep(5000); } return 0; }
static int tracer_dies(long opts, int calls) { int k[2]; pipe(k); int t = fork(); if (!t) { int p = fork(); if (!p) { if (calls) for (;;) { syscall(SYS_getppid); shared[0]++; } counts(); } moves(); pt(PTRACE_SEIZE, p, 0, opts | PTRACE_O_TRACESYSGOOD); if (calls) { pt(PTRACE_INTERRUPT, p, 0, 0); next(p); for (int i = 0; i < calls; i++) go(p, 0); } write(k[1], &p, 4); pause(); }
  int p, st; read(k[0], &p, 4); kill(t, SIGKILL); waitpid(t, &st, 0); int ok = opts ? gone(p) : moves(); kill(p, SIGKILL); return ok; }
static int as(int uid, int (*f)(int), int arg) { int st, p = fork(); if (!p) { signal(SIGALRM, SIG_DFL); alarm(10); if (setgid(uid) || setuid(uid)) _exit(99); prctl(PR_SET_DUMPABLE, 1); _exit(f(arg)); } waitpid(p, &st, 0); return st == 0; }
static int may_read(int p, long at) { long v = 0; struct iovec l = {&v, 8}, r = {(void *)at, 8}; long n = syscall(SYS_process_vm_readv, p, &l, 1, &r, 1, 0); return n == 8 && v == 0x5ec4e7 ? 0 : n == -1 && errno == EPERM && !v ? 1 : 2; }
static long secret = 0x5ec4e7; static int is_denied(int p) { return may_read(p, (long)&secret) != 1; } static int is_allowed(int p) { return may_read(p, (long)&secret) != 0; }
static int sleeper(int uid, int dumpable) { int p = fork(); if (!p) { if (uid) { setgid(uid); setuid(uid); } prctl(PR_SET_DUMPABLE, dumpable); for (;;) pause(); } usleep(20000); return p; }
static int foreign_memory(void) {
  int own = sleeper(1001, 1), root = sleeper(0, 1), closed = sleeper(1001, 0), other = sleeper(1002, 1); NEED(as(1001, is_allowed, own)); NEED(as(1001, is_denied, root)); NEED(as(1001, is_denied, closed)); NEED(as(1001, is_denied, other)); NEED(as(1002, is_denied, own)); end(own); own = root; NEED(!is_allowed(own));
  long v; struct iovec l = {&v, 8}, r = {&secret, 8}; NEED(fails(syscall(SYS_process_vm_readv, own, &l, 1, &r, 1, 1), EINVAL)); r.iov_base = (void *)8; NEED(fails(syscall(SYS_process_vm_readv, own, &l, 1, &r, 1, 0), EFAULT)); l.iov_base = (void *)8; r.iov_base = &secret; NEED(fails(syscall(SYS_process_vm_readv, own, &l, 1, &r, 1, 0), EFAULT));
  l.iov_base = &v; r.iov_base = (void *)0xffffffff80000000; NEED(fails(syscall(SYS_process_vm_readv, own, &l, 1, &r, 1, 0), EFAULT)); NEED(fails(syscall(SYS_process_vm_readv, 999999, &l, 1, &r, 1, 0), ESRCH)); end(own); end(closed); end(other); return 1;
}
static int much_memory(void) {  // more than one step, in odd pieces, and up to a hole
  size_t n = 9 << 20; unsigned *a = mmap(0, n + 8192, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0), *b = mmap(0, n + 8192, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0); for (size_t i = 0; i < n / 4; i++) a[i] = i * 2654435761u; mprotect((char *)a + n, 4096, PROT_NONE); int p = sleeper(0, 1); memset(a, 0, n);
  struct iovec l[3] = {{b, 5}, {(char *)b + 5, 3000001}, {(char *)b + 3000006, n - 3000006 + 4096}}, r[2] = {{a, 4000003}, {(char *)a + 4000003, n - 4000003 + 4096}}; long got = syscall(SYS_process_vm_readv, p, l, 3, r, 2, 0); int ok = got == n; if (!ok) printf("  got %ld of %zu\n", got, n); for (size_t i = 0; i < n / 4; i++) ok &= b[i] == (unsigned)(i * 2654435761u); end(p); munmap(a, n + 8192); munmap(b, n + 8192); return ok;
}
static void peeks(void) { secret = 0x77; for (;;) pause(); }
static int peek(void) { int p = start(peeks, 0); long v = 0; NEED(!pt(PTRACE_CONT, p, 0, 0)); usleep(20000); NEED(fails(pt(PTRACE_PEEKDATA, p, (long)&secret, (long)&v), ESRCH)); kill(p, SIGUSR2); NEED(next(p) == SIG(SIGUSR2)); NEED(!pt(PTRACE_PEEKDATA, p, (long)&secret, (long)&v) && v == 0x77); NEED(fails(pt(PTRACE_PEEKDATA, p, 8, (long)&v), EIO)); end(p); return 1; }
static int says_traceme(int x) { int st, p = fork(); if (!p) { execl(DIR "/calls-suid", "calls-suid", "traceme", (char *)0); _exit(98); } waitpid(p, &st, 0); return WIFEXITED(st) && WEXITSTATUS(st) == 60 ? 0 : 1; }
static void runs_suid(void) { int k = fork(), st; if (!k) { execl(DIR "/calls-suid", "calls-suid", "euid", (char *)0); _exit(98); } waitpid(k, &st, 0); _exit(WEXITSTATUS(st)); }
static int follows(int x) { int p = start(runs_suid, PTRACE_O_TRACEFORK); if (p < 0) return 97; pt(PTRACE_CONT, p, 0, 0); for (;;) { int st, w = waitpid(-1, &st, __WALL); if (w < 0) return 96; if (w == p && WIFEXITED(st)) return WEXITSTATUS(st) == 60 ? 0 : WEXITSTATUS(st); if (WIFSTOPPED(st)) pt(PTRACE_CONT, w, 0, WSTOPSIG(st) == SIGTRAP || WSTOPSIG(st) == SIGSTOP ? 0 : WSTOPSIG(st)); } }
static void filtered(void) { struct sock_filter f[] = {BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(struct seccomp_data, nr)), BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_getppid, 0, 1), BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_KILL_PROCESS), BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ALLOW)}; struct sock_fprog g = {4, f}; prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0); prctl(PR_SET_SECCOMP, 2, &g); syscall(SYS_getppid); }
static int filter_kills(void) { int st, p = start(filtered, PTRACE_O_TRACESYSGOOD); NEED(p > 0); do NEED(go(p, 0) == SYS); while (ask(p) != 80 || info.entry.nr != SYS_getppid); do st = go(p, 0); while (st == SYS); return WIFSIGNALED(st) && WTERMSIG(st) == SIGSYS; }
static int all_or_none(void) {  // the tracer is killed at any moment: every call that was told or not happens once
  for (int i = 0; i < 60; i++) { pipe2(fd, O_NONBLOCK); shared[3] = 0; int w = fork(); if (!w) { for (int k = 0; k < 3000; k++) if (write(fd[1], "z", 1) == 1) shared[3]++; else _exit(1); shared[4] = i + 1; for (;;) pause(); }
    int t = fork(); if (!t) { pt(PTRACE_SEIZE, w, 0, PTRACE_O_TRACESYSGOOD); pt(PTRACE_INTERRUPT, w, 0, 0); next(w); for (;;) go(w, 0); } struct timespec z = {0, 1000000 + i * 211111}; nanosleep(&z, 0); kill(t, SIGKILL); waitpid(t, 0, 0);
    int ok = 0; for (int k = 0; k < 1000 && !(ok = shared[4] == i + 1); k++) usleep(5000); char b[4096]; int n = read(fd[0], b, 4096); if (!ok || n != 3000 || shared[3] != 3000) printf("  round %d: %d written, %ld counted\n", i, n, shared[3]); end(w); close(fd[0]); close(fd[1]); if (!ok || n != 3000 || shared[3] != 3000) return 0; }
  return 1;
}
static void *one_byte(void *a) { syscall(SYS_write, fd[1], "k", 1); for (;;) pause(); }
static void many_write(void) { for (int i = 0; i < 8; i++) { pthread_t t; pthread_create(&t, 0, one_byte, 0); } one_byte(0); }
static int killed_before(int whole) {  // nine threads stand before a write that was told; SIGKILL: none of the writes happens
  for (int round = 0; round < 15; round++) { pipe2(fd, O_NONBLOCK); int p = start(many_write, PTRACE_O_TRACESYSGOOD | PTRACE_O_TRACECLONE), t[9], n = 0, st, w = p; NEED(p > 0); pt(PTRACE_SYSCALL, p, 0, 0);
    while (n < 9) { NEED((w = waitpid(-1, &st, __WALL)) > 0); if (st == SYS && ask(w) == 80 && info.entry.nr == SYS_write) t[n++] = w; else NEED(!pt(PTRACE_SYSCALL, w, 0, 0)); }
    if (whole) kill(p, SIGKILL); else syscall(SYS_tgkill, p, t[7], SIGKILL); while ((w = waitpid(-1, &st, __WALL)) > 0) if (WIFSTOPPED(st)) pt(PTRACE_CONT, w, 0, 0); char b[16]; int got = read(fd[0], b, 16); close(fd[0]); close(fd[1]); if (got != -1) { printf("  round %d: %d writes\n", round, got); return 0; } }
  return 1;
}
// Only ours: what would write is refused, filters that ask the tracer too, and ends that nobody asks for count as processes.
static void many(void) { int n = 0, e = 0; for (int i = 0; i < 30000 && e < 200; i++) { pthread_attr_t a; pthread_t t; pthread_attr_init(&a); pthread_attr_setdetachstate(&a, 1); pthread_attr_setstacksize(&a, 32768); if (pthread_create(&t, &a, thread, 0)) { e++; usleep(100); } else n++; } shared[5] = n; shared[6] = e; for (;;) pause(); }
static int uncollected(void) {
  shared[5] = shared[6] = 0; int me = getpid(), p = fork(); if (!p) { usleep(100000); many(); } pt(PTRACE_SEIZE, p, 0, PTRACE_O_TRACECLONE); int st, w, ends = 0;   // lets them run, and leaves the ends lying
  while (!shared[5]) { siginfo_t s = {0}; if (waitid(P_ALL, 0, &s, WSTOPPED | WNOHANG | __WALL) == 0 && s.si_pid) pt(PTRACE_CONT, s.si_pid, 0, 0); } long n = shared[5], e = shared[6]; printf("  %ld threads made, %ld refused\n", n, e); NEED(e > 0); while ((w = waitpid(-1, &st, WNOHANG | __WALL)) > 0) if (WIFEXITED(st)) ends++; else pt(PTRACE_CONT, w, 0, 0);
  printf("  %d ends told\n", ends); NEED(ends >= n - 1); int k = fork(); if (!k) _exit(0); NEED(k > 0); waitpid(k, 0, 0); end(p); return getpid() == me;
}
static int forgotten(void) {  // and when the tracer dies nothing of them stays: nine times as many as there may be processes, in all
  long all = 0, first = 0; for (int k = 0; k < 9; k++) { shared[5] = shared[6] = 0; int t = fork(), st; if (!t) { int p = fork(); if (!p) { prctl(PR_SET_PDEATHSIG, SIGKILL); usleep(20000); many(); } pt(PTRACE_SEIZE, p, 0, PTRACE_O_TRACECLONE); for (;;) { siginfo_t s = {0}; if (waitid(P_ALL, 0, &s, WSTOPPED | __WALL) == 0 && s.si_pid) pt(PTRACE_CONT, s.si_pid, 0, 0); } }
    while (!shared[5]) usleep(1000); all += shared[5]; kill(t, SIGKILL); waitpid(t, &st, 0); usleep(20000); if (!k) first = shared[5]; if (shared[5] < 400 || shared[5] < first * 3 / 4) { printf("  round %d: only %ld\n", k, shared[5]); return 0; } } return all > first * 6;
}
static int refused(void) { int p = start(peeks, 0); struct user_regs_struct r; NEED(!pt(PTRACE_GETREGS, p, 0, (long)&r)); NEED(fails(pt(PTRACE_SETREGS, p, 0, (long)&r), EPERM)); NEED(fails(pt(PTRACE_POKEDATA, p, (long)&secret, 1), EPERM)); NEED(fails(pt(6, p, 0, 1), EPERM)); NEED(fails(pt(PTRACE_SINGLESTEP, p, 0, 0), EPERM)); NEED(fails(pt(PTRACE_SETOPTIONS, p, 0, PTRACE_O_TRACESECCOMP), EINVAL));
  struct iovec l = {&r, 8}, q = {&secret, 8}; NEED(fails(syscall(SYS_process_vm_writev, p, &l, 1, &q, 1, 0), ENOSYS)); end(p); return 1; }

static void *noise(void *a) { for (long i = 0;; i++) { long x = MAP_FAILED != (void *)a; if (syscall(SYS_getppid) != shared[8] || x != 1) shared[9]++; shared[7]++; if (i % 40 == 0) { int st, k = fork(); if (!k) _exit(i % 100); if (waitpid(k, &st, 0) != k || st != (i % 100) << 8) shared[9]++; } if (i % 25 == 0) { pthread_t t; if (!pthread_create(&t, 0, thread, 0)) pthread_join(t, 0); } struct timespec z = {0, 1000}; if (i % 10 == 0 && nanosleep(&z, 0)) shared[9]++; } }
static int busy(int secs) {  // calls and ends must balance for every thread, whatever happens
  static int in[1 << 22], was[1 << 22][4]; long n = 0, ends = 0, odd = 0, rounds = 0; time_t stop = time(0) + secs;
  while (time(0) < stop) { rounds++; int p = fork(); if (!p) { shared[8] = getppid(); raise(SIGSTOP); pthread_t t; pthread_create(&t, 0, noise, 0); noise(0); } int st, w, q = 0; waitpid(p, &st, WUNTRACED); memset(in, 0, sizeof in); if (pt(PTRACE_SEIZE, p, 0, ALL | PTRACE_O_EXITKILL)) odd++; kill(p, SIGCONT); struct timespec a, b; clock_gettime(CLOCK_MONOTONIC, &a);
    for (int killed = 0; (w = waitpid(-1, &st, __WALL)) > 0;) { n++; if (WIFEXITED(st) || WIFSIGNALED(st)) { ends++; in[w] = 0; if (w == p) q = 1; continue; } int ev = st >> 16, sg = 0; if (st == SYS) { long l = ask(w); if (l == 80) { if (in[w]) odd++, printf("  %d: began twice\n", w); in[w] = 1 + info.entry.nr; } else if (l == 33) { if (!in[w] && info.exit.rval != 0) { odd++; struct user_regs_struct r = {0}; pt(PTRACE_GETREGS, w, 0, (long)&r); printf("  %d: ended without beginning: call %ld gave %ld, before that %x %x %x %x\n", w, (long)r.orig_rax, (long)r.rax, was[w][0], was[w][1], was[w][2], was[w][3]); } in[w] = 0; } else if (l != -1) odd++, printf("  info %ld\n", l); }
      else if (!ev) sg = WSTOPSIG(st); pt(PTRACE_SYSCALL, w, 0, sg); memmove(was[w] + 1, was[w], 12); was[w][0] = st == SYS ? info.op * 0x10000000 | (info.op == 1 ? (int)info.entry.nr : 0) : st; clock_gettime(CLOCK_MONOTONIC, &b); if (!killed && (b.tv_sec - a.tv_sec) * 1000 + (b.tv_nsec - a.tv_nsec) / 1000000 > 700) { killed = 1; kill(p, SIGKILL); } }
    if (!q) odd++; }
  int ok = !odd && !shared[9] && n > 500 && ends > rounds; printf("%s busy: %ld stops, %ld ends, %ld rounds, %ld odd, %ld wrong, %ld calls\n", ok ? "ok" : "WRONG", n, ends, rounds, odd, shared[9], shared[7]); return !ok;
}
int main(int c, char **v) {
  if (c > 1 && !strcmp(v[1], "euid")) return geteuid() == 0 ? 50 : 60;
  if (c > 1 && !strcmp(v[1], "traceme")) { setresuid(0, 0, 0); return pt(PTRACE_TRACEME, 0, 0, 0) == 0 ? 50 : errno == EPERM ? 60 : 61; }
  if (getpid() == 1) { int st, w, k = fork(); if (k) { while ((w = wait(&st)) > 0) if (w == k) return WEXITSTATUS(st); } }   // orphans must not come to the tracer
  setvbuf(stdout, 0, _IOLBF, 0); signal(SIGALRM, late); shared = mmap(0, 4096, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
  if (c > 2 && !strcmp(v[1], "busy")) return busy(atoi(v[2]));
  if (c > 1) { CHECK("what would write is refused", refused()); CHECK("ends that nobody asks for count as processes", uncollected()); CHECK("and go with their tracer", forgotten()); return bad != 0; }
  CHECK("a call before and after", plain()); CHECK("no call is missing", nothing_missing()); CHECK("a blocked call, interrupted by the tracer", interrupted()); CHECK("a blocked call, and a signal", handler_runs()); CHECK("a signal does not eat a call that was told", not_eaten());
  CHECK("fork, vfork, exec, exit", events()); CHECK("a thread ends", thread_ends()); CHECK("a thread takes its process's number", new_number()); CHECK("stopped with its process: LISTEN", listens()); CHECK("as strace starts", as_strace_starts());
  CHECK("the tracer dies: goes on", tracer_dies(0, 0) && tracer_dies(0, 1) && tracer_dies(0, 2) && tracer_dies(0, 3)); CHECK("the tracer dies: EXITKILL", tracer_dies(PTRACE_O_EXITKILL, 0) && tracer_dies(PTRACE_O_EXITKILL, 3)); CHECK("the tracer is killed at any moment: every call once", all_or_none());
  CHECK("memory of another user's process: refused", foreign_memory()); CHECK("9 MB of another process", much_memory()); CHECK("PEEKDATA", peek()); CHECK("TRACEME under a tracer with fewer rights: refused", as(1001, says_traceme, 0));
  CHECK("set-user-ID program of a followed child: not root", as(1001, follows, 0)); CHECK("killed by its own filter", filter_kills()); CHECK("killed before calls that were told: none happens", killed_before(1) && killed_before(0)); return bad != 0;
}
