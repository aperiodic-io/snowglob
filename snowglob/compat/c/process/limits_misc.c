// getrlimit/setrlimit effects, uname, prctl, getpriority, times, sysconf
#include "t.h"
#include <sys/prctl.h>
#include <sys/resource.h>
#include <sys/utsname.h>
#include <sys/times.h>
int main(void) {
    struct rlimit r = {10, 1024};
    R(setrlimit(RLIMIT_NOFILE, &r));
    int n = 0; while (dup(1) >= 0) n++;
    out("stopped with %s\n", ename(errno)); OK(n <= 8 && n >= 5);
    R(fcntl(1, F_DUPFD, 10));
    for (int i = 3; i < 10; i++) close(i);
    int p[2]; close(0); for (int i = 0; i < 9; i++) dup(1);
    for (int i = 4; i < 10; i++) close(i);
    r = (struct rlimit){20, 10}; R(setrlimit(RLIMIT_NOFILE, &r));
    R(getrlimit(RLIMIT_NOFILE, &r)); out("%ld %ld\n", (long)r.rlim_cur, (long)r.rlim_max);
    R(pipe(p));
    R(getrlimit(99, &r));
    R(getrlimit(RLIMIT_STACK, &r)); out("stack %ld\n", (long)r.rlim_cur);
    r = (struct rlimit){100, 100};
    pid_t c = MUST(fork());
    if (!c) {
        signal(SIGXFSZ, SIG_IGN); MUST(setrlimit(RLIMIT_FSIZE, &r));
        int fd = MUST(open("f", O_CREAT | O_WRONLY, 0644)); char b[150] = {0};
        R(write(fd, b, 150)); R(write(fd, b, 1)); signal(SIGXFSZ, SIG_DFL); write(fd, b, 1); _exit(0);
    }
    reap("fsize", c);
    struct utsname u; R(uname(&u)); out("%s %s\n", u.sysname, u.nodename); OK(atoi(u.release) >= 4);
    R(getpriority(PRIO_PROCESS, 0) - 0); R(setpriority(PRIO_PROCESS, 0, 5)); R(getpriority(PRIO_PROCESS, 0)); R(nice(3));
    R(prctl(PR_SET_NAME, "0123456789abcdefXYZ")); char nm[17]; prctl(PR_GET_NAME, nm); out("%s\n", nm);
    R(prctl(PR_SET_PDEATHSIG, SIGKILL)); int s; R(prctl(PR_GET_PDEATHSIG, &s)); R(s);
    R(prctl(PR_GET_DUMPABLE)); R(prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0)); R(prctl(PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0)); R(prctl(99999));
    struct tms t; OK(times(&t) != -1);
    struct rusage ru; R(getrusage(RUSAGE_SELF, &ru)); R(getrusage(77, &ru));
    R(sysconf(_SC_PAGESIZE)); R(sysconf(_SC_CLK_TCK)); OK(sysconf(_SC_NPROCESSORS_ONLN) >= 1); OK(sysconf(_SC_PHYS_PAGES) > 0);
    cpu_set_t cs; R(sched_getaffinity(0, sizeof cs, &cs)); OK(CPU_COUNT(&cs) >= 1); R(sched_yield());
    return 0;
}
