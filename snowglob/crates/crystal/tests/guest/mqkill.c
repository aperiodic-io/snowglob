// A notification registered by one user must not become a signal to a process with other rights:
// the registration is not carried over exec of a program (the descriptor is close-on-exec), nor to the next owner of the pid.
#include "t.h"
#include <mqueue.h>
#include <grp.h>
int main(int c, char **v) {
    struct mq_attr a = {.mq_maxmsg = 4, .mq_msgsize = 64};
    if (c > 1) { printf("after exec uid %d euid %d\n", getuid(), geteuid()); fflush(stdout); write(atoi(v[1]), "r", 1); sleep(1); puts("survived"); fflush(stdout); _exit(0); }
    char self[256] = "/proc/self/exe"; ssize_t n = readlink("/proc/self/exe", self, 255); self[n > 0 ? n : 0] = 0;
    chmod(self, 04755);
    mq_unlink("/kill"); int pp[2]; pipe(pp); umask(0);
    mqd_t q = mq_open("/kill", O_CREAT | O_RDWR | O_NONBLOCK, 0666, &a);
    // Opened before the rights go: the directory of the test may be closed to other users.
    int exe = open(self, O_PATH | O_CLOEXEC);
    fflush(stdout); pid_t k = fork();
    if (!k) { setgroups(0, 0); setresgid(1000, 1000, 1000); setresuid(1000, 1000, 1000); 
        struct sigevent ev = {.sigev_notify = SIGEV_SIGNAL, .sigev_signo = SIGKILL};
        if (mq_notify(q, &ev)) _exit(7);
        char s[9]; sprintf(s, "%d", pp[1]); char *av[] = {"t", s, NULL}; fexecve(exe, av, environ); perror("exec"); _exit(8); }
    close(pp[1]);
    char x; if (read(pp[0], &x, 1) != 1) puts("no exec");
    pid_t j = fork(); if (!j) { setgroups(0, 0); setresgid(1000, 1000, 1000); setresuid(1000, 1000, 1000); _exit(mq_send(q, "x", 1, 0) != 0); }
    int s; waitpid(j, &s, 0); waitpid(k, &s, 0); printf("%s %d\n", WIFSIGNALED(s) ? "killed by" : "exit", WIFSIGNALED(s) ? WTERMSIG(s) : WEXITSTATUS(s));
    mq_unlink("/kill"); chmod(self, 0755);
    return 0;
}
