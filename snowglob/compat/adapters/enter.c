// enter ROOT CWD PROGRAM [ARG]...: the last step of the sandbox inside the linux-vm guest, where the
// image roots have no unshare(1) with --root. New session, chroot, chdir, fixed limits, exec.
#define _GNU_SOURCE
#include <signal.h>
#include <stdio.h>
#include <sys/prctl.h>
#include <sys/resource.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>
int main(int c, char **v) {
    if (c < 4) return 125;
    prctl(PR_SET_PDEATHSIG, SIGKILL); // a time limit kills our parent; the whole namespace follows
    pid_t p = fork(); // this process stays pid 1 of the namespace and reaps orphans
    if (p) {
        int st, r = 125;
        for (pid_t q; (q = wait(&st)) > 0;)
            if (q == p) { r = WIFSIGNALED(st) ? 128 + WTERMSIG(st) : WEXITSTATUS(st); break; }
        return r;
    }
    struct rlimit core = {0, 0}, files = {1024, 1024}, stack = {8 << 20, RLIM_INFINITY};
    setrlimit(RLIMIT_CORE, &core);
    setrlimit(RLIMIT_NOFILE, &files);
    setrlimit(RLIMIT_STACK, &stack);
    umask(022);
    setsid();
    if (chroot(v[1]) || chdir(v[2])) { perror(v[1]); return 126; }
    execvp(v[3], v + 3);
    perror(v[3]);
    return 127;
}
