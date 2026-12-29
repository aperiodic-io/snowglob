// execve: argv, envp, inherited state, errors, scripts, fexecve
#include "t.h"
extern char **environ;
int main(int c, char **v) {
    if (c > 1 && !strcmp(v[1], "show arg")) { out("argc %d:", c); for (int i = 1; i < c; i++) out(" [%s]", v[i]); out("\n"); return 43; }
    if (c > 1 && !strcmp(v[1], "show")) {
        out("argc %d:", c); for (int i = 0; i < c; i++) out(" [%s]", v[i]); out("\n");
        out("env:"); for (char **e = environ; *e; e++) out(" [%s]", *e); out("\n");
        sigset_t s; sigprocmask(0, 0, &s);
        struct sigaction a, b; sigaction(SIGUSR1, 0, &a); sigaction(SIGUSR2, 0, &b);
        sigset_t q; sigpending(&q);
        out("mask usr1 %d, usr1 %s, usr2 %s, pending %d\n", sigismember(&s, SIGUSR1), a.sa_handler == SIG_DFL ? "default" : "other",
            b.sa_handler == SIG_IGN ? "ignored" : "other", sigismember(&q, SIGUSR1));
        mode_t m = umask(0); out("umask %o\n", m);
        return 42;
    }
    char self[PATH_MAX] = {0}; MUST(readlink("/proc/self/exe", self, sizeof self - 1));
    char *env[] = {"A=1", "EMPTY=", 0};
    signal(SIGUSR1, (void (*)(int))ename); signal(SIGUSR2, SIG_IGN); umask(077);
    sigset_t s; sigemptyset(&s); sigaddset(&s, SIGUSR1); sigprocmask(SIG_BLOCK, &s, 0); raise(SIGUSR1);
    pid_t p = MUST(fork());
    if (!p) { char *a[] = {"custom name", "show", "", "two words", 0}; execve(self, a, env); _exit(1); }
    reap("exec", p);
    p = MUST(fork());
    if (!p) { char *a[] = {"fd", "show", 0}; int fd = MUST(open(self, O_RDONLY)); environ = env; fexecve(fd, a, env); out("%s\n", ename(errno)); _exit(1); }
    reap("fexecve", p);
    umask(022);
    char b[PATH_MAX + 32]; snprintf(b, sizeof b, "#!%s show arg\n", self); put("script", b); MUST(chmod("script", 0755));
    p = MUST(fork());
    if (!p) { char *a[] = {"ignored", "script-arg", 0}; execve("./script", a, env); out("%s\n", ename(errno)); _exit(1); }
    reap("script", p);
    snprintf(b, sizeof b, "#!%s\n", self); put("show", b); MUST(chmod("show", 0755));
    char *a[] = {"x", 0};
    R(execve("missing", a, env)); R(execve(".", a, env)); R(execve("script/x", a, env));
    put("text", "echo hi\n"); MUST(chmod("text", 0755)); R(execve("text", a, env));
    put("empty", ""); MUST(chmod("empty", 0755)); R(execve("empty", a, env));
    put("badelf", "\177ELFgarbage-garbage-garbage"); MUST(chmod("badelf", 0755)); R(execve("badelf", a, env));
    put("badinterp", "#!/no/such\n"); MUST(chmod("badinterp", 0755)); R(execve("badinterp", a, env));
    put("noexec", "x"); R(execve("noexec", a, env));
    return 0;
}
