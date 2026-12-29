#include "t.h"
static volatile int got, code, val; static volatile long addr; static sigjmp_buf jb;
static void h(int s, siginfo_t *i, void *u) { got = s; code = i->si_code; val = i->si_value.sival_int; }
static void nest(int s) { static int depth; depth++; char m[40]; write(1, m, sprintf(m, "in %d depth %d\n", s, depth)); if (s == SIGUSR1) raise(SIGUSR2); depth--; }
static void segv(int s, siginfo_t *i, void *u) { addr = (long)i->si_addr; code = i->si_code; siglongjmp(jb, 1); }
static void onstack(int s) { int x; stack_t o; sigaltstack(0, &o); val = (char *)&x >= (char *)o.ss_sp && (char *)&x < (char *)o.ss_sp + o.ss_size; code = o.ss_flags; }
static void fp(int s) { asm("pxor %%xmm0, %%xmm0\n pxor %%xmm9, %%xmm9" ::: "xmm0", "xmm9"); }
static void *thr(void *a) { sigset_t s; int n; sigfillset(&s); sigwait(&s, &n); return (void *)(long)n; }
/* Until `p` waits in the system call it is about to make: seen asleep several times in a row. Only
   after that a signal is certain to interrupt the call, and not to come too early and be missed. */
static void asleep(pid_t p) {
    char n[40], b[400]; sprintf(n, "/proc/%d/stat", p);
    for (int k = 0; k < 5; usleep(4000)) { int f = open(n, O_RDONLY), r = read(f, b, sizeof b - 1); close(f); b[r > 0 ? r : 0] = 0; char *c = strrchr(b, ')'); k = c && c[2] == 'S' ? k + 1 : 0; }
}
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    struct sigaction a = {0}; a.sa_sigaction = h; a.sa_flags = SA_SIGINFO; sigaction(SIGUSR1, &a, 0);
    raise(SIGUSR1); P(got); P(code); kill(getpid(), SIGUSR1); P(code); union sigval v = {42}; sigqueue(getpid(), SIGUSR1, v); P(code); P(val);
    signal(SIGUSR1, nest); signal(SIGUSR2, nest); raise(SIGUSR1);
    sigset_t s, o; sigemptyset(&s); sigaddset(&s, SIGUSR1); sigprocmask(SIG_BLOCK, &s, &o); raise(SIGUSR1); raise(SIGUSR1); sigpending(&o); P(sigismember(&o, SIGUSR1)); puts("unblock"); sigprocmask(SIG_UNBLOCK, &s, 0);
    a.sa_sigaction = segv; a.sa_flags = SA_SIGINFO | SA_NODEFER; sigaction(SIGSEGV, &a, 0); sigaction(SIGBUS, &a, 0); sigaction(SIGILL, &a, 0); sigaction(SIGTRAP, &a, 0);
    if (!sigsetjmp(jb, 1)) *(volatile int *)0x10 = 1; P(addr); P(code); char *ro = mmap(0, 4096, 1, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0); if (!sigsetjmp(jb, 1)) *(volatile char *)ro = 1; P(addr == (long)ro); P(code);
    int f = open("/tmp/bus", O_RDWR | O_CREAT, 0600); char *m = mmap(0, 4096, 3, MAP_SHARED, f, 0); if (!sigsetjmp(jb, 1)) *(volatile char *)m; P(addr == (long)m); P(code); unlink("/tmp/bus");
    if (!sigsetjmp(jb, 1)) asm("ud2"); P(code); if (!sigsetjmp(jb, 1)) asm("int3"); P(code);
    stack_t st = {malloc(65536), 0, 65536}; sigaltstack(&st, 0); struct sigaction b = {0}; b.sa_handler = onstack; b.sa_flags = SA_ONSTACK; sigaction(SIGHUP, &b, 0); raise(SIGHUP); P(val); P(code); sigaltstack(0, &st); P(st.ss_flags);
    signal(SIGURG, fp); long bits; int me0 = getpid(); { long r = SYS_kill, in = 0x4004000000000000; asm volatile("movq %2, %%xmm9\n syscall\n movq %%xmm9, %0" : "=&r"(bits), "+a"(r) : "r"(in), "D"((long)me0), "S"((long)SIGURG) : "xmm9", "rcx", "r11", "memory"); } P(bits == 0x4004000000000000);
    int p[2]; pipe(p); char c; pid_t me = getpid(); b.sa_handler = nest; b.sa_flags = 0; sigaction(SIGUSR2, &b, 0);
    if (!fork()) { asleep(me); kill(me, SIGUSR2); _exit(0); } P(read(p[0], &c, 1)); wait(0);
    b.sa_flags = SA_RESTART; sigaction(SIGUSR2, &b, 0); if (!fork()) { asleep(me); kill(me, SIGUSR2); usleep(20000); write(p[1], "q", 1); _exit(7); } P(read(p[0], &c, 1)); int w; while (wait(&w) < 0); P(w);
    struct timespec ts = {30, 0}, rem = {0}; if (!fork()) { asleep(me); kill(me, SIGUSR2); _exit(0); } P(nanosleep(&ts, &rem)); P(rem.tv_sec < 30 && rem.tv_sec * 1000000000 + rem.tv_nsec > 0); wait(0);
    sigemptyset(&s); sigaddset(&s, SIGUSR1); sigprocmask(SIG_BLOCK, &s, 0); raise(SIGUSR1); sigemptyset(&s); P(sigsuspend(&s));
    sigemptyset(&s); sigaddset(&s, SIGTERM); sigprocmask(SIG_BLOCK, &s, 0); sigqueue(getpid(), SIGTERM, v); siginfo_t si; P(sigtimedwait(&s, &si, 0)); P(si.si_value.sival_int); ts.tv_sec = 0; ts.tv_nsec = 1000; P(sigtimedwait(&s, &si, &ts));
    int sf = signalfd(-1, &s, SFD_NONBLOCK); struct signalfd_siginfo ssi; P(read(sf, &ssi, sizeof ssi)); raise(SIGTERM); P(read(sf, &ssi, sizeof ssi)); P(ssi.ssi_signo); P(ssi.ssi_pid == getpid());
    pid_t k; int sig[] = {SIGTERM, SIGKILL, SIGUSR1, SIGCHLD}; for (int i = 0; i < 4; i++) { if (!(k = fork())) { signal(sig[i], SIG_DFL); signal(SIGALRM, SIG_DFL); sigfillset(&s); sigprocmask(SIG_UNBLOCK, &s, 0); alarm(30); pause(); _exit(9); } asleep(k); if (i == 3) kill(k, SIGALRM); kill(k, sig[i]); waitpid(k, &w, 0); P(w & 0x7f); }
    if (!(k = fork())) { for (;;) pause(); } kill(k, SIGSTOP); P(waitpid(k, &w, WUNTRACED) == k); P(WIFSTOPPED(w)); kill(k, SIGCONT); P(waitpid(k, &w, WCONTINUED) == k); P(WIFCONTINUED(w)); kill(k, SIGKILL); P(waitpid(k, &w, 0) == k); P(w);
    P(kill(getpid(), 0)); P(kill(99999999, 0)); P(kill(getpid(), 77)); P(sigaction(SIGKILL, &a, 0)); P(wait(0));
    struct itimerval it = {{0, 50000}, {0, 50000}}; signal(SIGALRM, nest); sigemptyset(&s); sigaddset(&s, SIGALRM); sigprocmask(SIG_BLOCK, &s, &o); setitimer(ITIMER_REAL, &it, 0); for (int i = 0; i < 2; i++) sigsuspend(&o); memset(&it, 0, sizeof it); setitimer(ITIMER_REAL, &it, 0); signal(SIGALRM, SIG_IGN); /* in this order: a blocked signal is kept though it is ignored, and the thread below would get it */
    sigfillset(&s); sigprocmask(SIG_BLOCK, &s, 0); pthread_t t; void *r; pthread_create(&t, 0, thr, 0); usleep(1000); pthread_kill(t, SIGQUIT); pthread_join(t, &r); P((long)r);
    signal(SIGCHLD, SIG_IGN); if (!fork()) _exit(1); P(wait(0));
}
