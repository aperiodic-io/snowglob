#include "t.h"
static void h(int s) {}
int main(int c, char **v) {
    int st; setvbuf(stdout, 0, _IONBF, 0);
    if (c > 1) { printf("exec %s %s %s\n", v[0], v[1], getenv("X")); int f = atoi(v[1]); P(fcntl(f, F_GETFD)); P(fcntl(f + 1, F_GETFD)); struct sigaction a; sigaction(SIGUSR1, 0, &a); P(a.sa_handler == SIG_IGN); sigaction(SIGUSR2, 0, &a); P(a.sa_handler == SIG_DFL); return 5; }
    signal(SIGUSR1, SIG_IGN); signal(SIGUSR2, h); int f = open("/dev/null", O_RDONLY | O_CLOEXEC); dup2(f, 40); dup3(f, 41, O_CLOEXEC);
    if (!fork()) { char *av[] = {"zero", "40", 0}, *e[] = {"X=yes", 0}; execve("/proc/self/exe", av, e); _exit(1); } wait(&st); P(WEXITSTATUS(st));
    char *av[] = {"/tmp/s", "a b", 0}, *e[] = {"X=yes", 0};
    f = open("/tmp/s", O_WRONLY | O_CREAT, 0755); write(f, "#!/exec 40\n", 11);
    P(execve("/tmp/s", av, e)); close(f);
    execve("/tmp/s", av, e); P(0);
}
