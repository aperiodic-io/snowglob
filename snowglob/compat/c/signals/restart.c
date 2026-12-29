// EINTR and SA_RESTART for read, waitpid, nanosleep, pause, poll and sleeping writes
#include "t.h"
#include <poll.h>
static volatile int hits; static void h(int s) { hits++; }
static void set(int flags) { struct sigaction a = {.sa_handler = h, .sa_flags = flags}; sigaction(SIGUSR1, &a, 0); }
static pid_t later(int wfd) { pid_t me = getpid(), p = MUST(fork()); if (!p) { ms(50); kill(me, SIGUSR1); ms(50); if (wfd >= 0) wr(wfd, "x", 1); _exit(0); } return p; }
int main(void) {
    int p[2]; char b[4]; MUST(pipe(p)); pid_t c;
    set(0); c = later(p[1]); R(read(p[0], b, 1)); R(hits); reap("child", c); R(read(p[0], b, 1));
    set(SA_RESTART); c = later(p[1]); R(read(p[0], b, 1)); R(hits); reap("child", c);
    int st; set(0); c = later(-1); R(waitpid(c, &st, 0)); reap("child", c);
    set(SA_RESTART); c = later(-1); OK(waitpid(c, &st, 0) == c);
    struct pollfd f = {p[0], POLLIN, 0}; c = later(-1); R(poll(&f, 1, 5000)); reap("child", c);
    struct timespec t = {5, 0}, rem = {0, 0}; c = later(-1); R(nanosleep(&t, &rem)); OK(rem.tv_sec == 4 && rem.tv_nsec > 0); reap("child", c);
    c = later(-1); PT(clock_nanosleep(CLOCK_MONOTONIC, 0, &t, &rem)); reap("child", c);
    c = later(-1); R(pause()); reap("child", c);
    signal(SIGUSR1, SIG_IGN); c = later(p[1]); R(read(p[0], b, 1)); reap("child", c);
    return 0;
}
