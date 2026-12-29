// exit codes, waitpid variants, WNOHANG, ECHILD, waitid, orphans, SIGCHLD disposition
#include "t.h"
int main(void) {
    int st;
    R(wait(NULL));
    pid_t p = MUST(fork()); if (!p) _exit(300);
    OK(waitpid(p, &st, 0) == p); wstat("exit(300)", st);
    R(waitpid(p, &st, 0));
    gate g = gate_new();
    p = MUST(fork()); if (!p) { await(g); _exit(1); }
    R(waitpid(p, &st, WNOHANG)); R(waitpid(-1, &st, WNOHANG)); post(g); reap("child", p);
    p = MUST(fork()); if (!p) { raise(SIGKILL); _exit(1); } reap("self kill", p);
    p = MUST(fork()); if (!p) abort(); reap("abort", p);
    p = MUST(fork()); if (!p) { *(volatile int *)8 = 1; _exit(1); } reap("segv", p);
    p = MUST(fork()); if (!p) pause(); kill(p, SIGTERM); reap("term", p);
    R(waitpid(1, &st, 0)); R(waitpid(-1, &st, 0x1000000)); R(waitpid(-1, &st, 0));
    // several at once
    int code = 0;
    for (int i = 1; i <= 20; i++) if (!MUST(fork())) _exit(i);
    for (int i = 0; i < 20; i++) { MUST(wait(&st)); code += WEXITSTATUS(st); }
    R(code);
    siginfo_t si = {0};
    p = MUST(fork()); if (!p) _exit(7);
    R(waitid(P_PID, p, &si, WEXITED | WNOWAIT));
    OK(si.si_pid == p); OK(si.si_code == CLD_EXITED); R(si.si_status); OK(si.si_signo == SIGCHLD);
    R(waitid(P_PID, p, &si, WEXITED)); R(waitid(P_PID, p, &si, WEXITED)); R(waitid(P_ALL, 0, &si, 0));
    p = MUST(fork()); if (!p) { raise(SIGUSR1); _exit(0); }
    R(waitid(P_ALL, 0, &si, WEXITED)); OK(si.si_code == CLD_KILLED); OK(si.si_status == SIGUSR1);
    // the child of a dead parent is adopted by someone else
    int pi[2]; MUST(pipe(pi));
    p = MUST(fork());
    if (!p) { pid_t me = getpid(); if (!MUST(fork())) { while (getppid() == me) ms(1); wr(pi[1], "adopted", 7); _exit(0); } _exit(0); }
    reap("parent of orphan", p); close(pi[1]);
    char b[16] = {0}; R(read(pi[0], b, 15)); out("%s\n", b); R(wait(NULL));
    // ignoring SIGCHLD reaps automatically
    signal(SIGCHLD, SIG_IGN);
    p = MUST(fork()); if (!p) _exit(3);
    R(waitpid(p, &st, 0));
    return 0;
}
