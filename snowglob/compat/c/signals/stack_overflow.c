// running off the main thread's stack: SIGSEGV with SEGV_MAPERR, handled on the alternate stack
#include "t.h"
#include <setjmp.h>
static sigjmp_buf jb; static int code; static char alt[65536];
static void h(int s, siginfo_t *i, void *c) { code = i->si_code; siglongjmp(jb, s); }
static int __attribute__((noinline)) deep(int n) { volatile char b[4096]; b[0] = n; return deep(n + 1) + b[0]; }
int main(void) {
    stack_t ss = {.ss_sp = alt, .ss_size = sizeof alt}; sigaltstack(&ss, 0);
    struct sigaction a = {.sa_sigaction = h, .sa_flags = SA_SIGINFO | SA_ONSTACK}; sigaction(SIGSEGV, &a, 0);
    int s = sigsetjmp(jb, 1); if (!s) deep(0);
    out("%s, %s\n", sname(s), code == SEGV_MAPERR ? "SEGV_MAPERR" : code == SEGV_ACCERR ? "SEGV_ACCERR" : "other code");
    return 0;
}
