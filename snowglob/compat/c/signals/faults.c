// synchronous faults: si_code, si_addr, recovery by siglongjmp, alternate stack, blocked fault kills
#include "t.h"
#include <setjmp.h>
#include <sys/resource.h>
static sigjmp_buf jb; static void *addr; static int code, onalt; static char alt[65536];
static void h(int s, siginfo_t *i, void *c) { char x; addr = i->si_addr; code = i->si_code; onalt = &x >= alt && &x < alt + sizeof alt; siglongjmp(jb, s); }
#define TRY(x) do { int s_ = sigsetjmp(jb, 1); if (!s_) { x; out("%s: no fault\n", #x); } else out("%s: %s code %d alt %d\n", #x, sname(s_), code, onalt); } while (0)
static int __attribute__((noinline)) deep(int n) { volatile char b[4096]; b[0] = n; return deep(n + 1) + b[0]; }
#pragma GCC diagnostic ignored "-Winfinite-recursion"
int main(void) {
    stack_t ss = {.ss_sp = alt, .ss_size = sizeof alt}, os; R(sigaltstack(&ss, 0)); R(sigaltstack(0, &os)); OK(os.ss_sp == alt); R(os.ss_flags);
    struct sigaction a = {.sa_sigaction = h, .sa_flags = SA_SIGINFO | SA_ONSTACK};
    int sg[] = {SIGSEGV, SIGBUS, SIGILL, SIGFPE, SIGTRAP}; for (int i = 0; i < 5; i++) sigaction(sg[i], &a, 0);
    TRY(*(volatile int *)0x1234 = 1); OK(addr == (void *)0x1234);
    char *ro = mmap(0, 4096, PROT_READ, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0); TRY(*(volatile char *)ro = 1); OK(addr == ro);
    void *nx = mmap(0, 4096, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0); TRY(((void (*)(void))nx)()); OK(addr == nx);
    int fd = MUST(open("e", O_CREAT | O_RDWR, 0644)); char *e = mmap(0, 4096, PROT_READ, MAP_SHARED, fd, 0); TRY(*(volatile char *)e); OK(addr == e);
#ifdef __riscv
    TRY(__asm__ volatile(".4byte 0")); TRY(__asm__ volatile("ebreak"));
#endif
    a.sa_flags = SA_SIGINFO; sigaction(SIGSEGV, &a, 0); TRY(*(volatile int *)0x1234 = 1);
    ss.ss_size = 100; R(sigaltstack(&ss, 0)); ss.ss_flags = SS_DISABLE; R(sigaltstack(&ss, 0));
    volatile int z = 0; (void)z;
    pid_t p = MUST(fork());
    if (!p) { sigset_t s; sigemptyset(&s); sigaddset(&s, SIGSEGV); sigprocmask(SIG_BLOCK, &s, 0); *(volatile int *)8 = 1; _exit(0); }
    reap("blocked SIGSEGV", p);
    p = MUST(fork()); if (!p) { signal(SIGSEGV, SIG_IGN); *(volatile int *)8 = 1; _exit(0); } reap("ignored SIGSEGV", p);
    p = MUST(fork()); if (!p) { signal(SIGSEGV, SIG_DFL); deep(0); _exit(0); } reap("stack overflow", p);
    return 0;
}
