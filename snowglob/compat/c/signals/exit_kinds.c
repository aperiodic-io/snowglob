// default action of every standard signal
#include "t.h"
int main(void) {
    for (int s = 1; s < 32; s++) {
        pid_t p = MUST(fork());
        if (!p) { setpgid(0, 0); raise(s); _exit(0); }  // own group with a parent in the session: not orphaned
        int st; MUST(waitpid(p, &st, WUNTRACED)); wstat(sname(s), st);
        if (WIFSTOPPED(st)) { kill(p, SIGKILL); waitpid(p, &st, 0); }
    }
    pid_t p = MUST(fork()); if (!p) { raise(SIGRTMIN); _exit(0); } reap("SIGRTMIN", p);
    // a process group with no parent in its session cannot be stopped from the terminal
    p = MUST(fork()); if (!p) { setsid(); if (!fork()) { raise(SIGTSTP); raise(SIGTTIN); raise(SIGTTOU); out("orphaned group: not stopped\n"); _exit(0); } wait(0); _exit(0); }
    reap("orphaned group", p);
    return 0;
}
