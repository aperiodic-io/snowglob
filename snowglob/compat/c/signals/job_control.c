// stop and continue as seen by the parent, process groups, sessions, kill to a group
#include "t.h"
static volatile int cont; static void h(int s) { cont++; }
int main(void) {
    int st; gate g = gate_new(), r = gate_new();
    pid_t p = MUST(fork()); if (!p) { signal(SIGCONT, h); post(g); while (!cont) ms(1); await(r); _exit(cont); }
    await(g); kill(p, SIGSTOP); OK(waitpid(p, &st, WUNTRACED) == p); wstat("stop", st);
    R(waitpid(p, &st, WNOHANG)); kill(p, SIGCONT); OK(waitpid(p, &st, WCONTINUED) == p); wstat("cont", st); post(r); reap("child", p);
    p = MUST(fork()); if (!p) { setpgid(0, 0); raise(SIGTSTP); _exit(5); } waitpid(p, &st, WUNTRACED); wstat("tstp", st); kill(p, SIGKILL); reap("killed while stopped", p);
    // groups
    OK(getpgrp() == getpgid(0)); OK(getsid(0) > 0);
    pid_t a = MUST(fork()); if (!a) { setpgid(0, 0); post(g); pause(); } await(g); OK(getpgid(a) == a);
    pid_t b = MUST(fork()); if (!b) pause(); R(setpgid(b, a)); OK(getpgid(b) == a); R(kill(-a, 0)); R(kill(-a, SIGTERM)); reap("a", a); reap("b", b); R(kill(-a, 0));
    a = MUST(fork()); if (!a) { setpgid(0, 0); _exit(1); } ms(20); R(waitpid(-a, &st, 0) == a); R(waitpid(-a, &st, 0));
    a = MUST(fork());
    if (!a) { OK(setsid() == getpid()); OK(getpgrp() == getpid()); OK(getsid(0) == getpid()); R(setsid()); R(setpgid(0, 0));
        pid_t c = MUST(fork()); if (!c) { OK(getsid(0) == getppid()); OK(setsid() == getpid()); _exit(0); } reap("grandchild", c); _exit(0); }
    reap("session", a);
    R(setpgid(1, 1)); R(setpgid(0, -1)); R(getpgid(99999999)); R(getsid(99999999)); R(tcgetpgrp(0));
    return 0;
}
