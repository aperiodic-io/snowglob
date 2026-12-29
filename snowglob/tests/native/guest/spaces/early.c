// What a signal does to a waiting call: with something to take, and without. Same lines on Linux and here.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/select.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
static volatile int hits; static void h(int s) { hits++; }
static int p[2], q[2], l; static struct sockaddr_un a = {AF_UNIX, "\0early"};
// Until `who` waits in its call. After a fixed time instead, a busy host had not let it get there, and the signal was gone before the call: no end, or 0.
static void asleep(int who) {
  char n[40], b[400]; sprintf(n, "/proc/%d/stat", who);
  for (;;) { int d = open(n, O_RDONLY), r = read(d, b, sizeof b - 1); close(d); if (r <= 0) { puts("no /proc"); exit(1); } b[r] = 0; char *e = strrchr(b, ')'); if (e && e[2] == 'S') return; usleep(200); }
}
static int call(int k) {
  char b[9]; struct pollfd f = {p[0], POLLIN}; fd_set s; struct epoll_event e; struct timespec t = {5}; sigset_t none; sigemptyset(&none); FD_ZERO(&s); FD_SET(p[0], &s);
  switch (k) {
  case 0: return read(p[0], b, 1); case 1: return recv(q[0], b, 1, 0); case 2: return poll(&f, 1, 5000); case 3: return ppoll(&f, 1, &t, &none); case 4: return select(p[0] + 1, &s, 0, 0, 0); case 5: return pselect(p[0] + 1, &s, 0, 0, &t, &none);
  case 6: { int d = epoll_create1(0); e.events = EPOLLIN; epoll_ctl(d, 1, p[0], &e); int r = epoll_wait(d, &e, 1, 5000), x = errno; close(d); errno = x; return r; }
  case 7: { int d = accept(l, 0, 0); if (d >= 0) { close(d); return 1; } return d; } case 9: return waitpid(-1, 0, 0) > 0 ? 1 : -1; case 10: return pause();
  } return 0;
}
int main() {
  static const char *n[] = {"read", "recv", "poll", "ppoll", "select", "pselect", "epoll_wait", "accept", "-", "wait", "pause"};
  for (int restart = 0; restart < 2; restart++) { struct sigaction x = {0}; x.sa_handler = h; x.sa_flags = restart ? SA_RESTART : 0; sigaction(SIGUSR1, &x, 0);
    for (int k = 0; k < 11; k++) for (int data = 0; data < 2; data++) { if (!data && restart && k != 2 && k != 3 && k != 4 && k != 5 && k != 6 && k != 10) continue; if (k == 8 || k == 10 && data) continue; int one = 0, other = 0, err = 0; hits = 0;
      for (int i = 0; i < 30; i++) { pipe(p); socketpair(AF_UNIX, SOCK_STREAM, 0, q); l = socket(AF_UNIX, SOCK_STREAM, 0); bind(l, (void *)&a, 8); listen(l, 4); int me = getpid(), c = fork();
        if (!c) { asleep(me); usleep(1000); int d = 0; if (data) { write(p[1], "x", 1); write(q[1], "x", 1); d = socket(AF_UNIX, SOCK_STREAM, 0); connect(d, (void *)&a, 8); } if (k == 9 && data) { if (!fork()) { usleep(3000); kill(me, SIGUSR1); _exit(0); } _exit(0); } kill(me, SIGUSR1); usleep(k == 9 ? 9000 : 0); _exit(0); }
        errno = 0; int r = call(k); if (r == 1) one++; else if (r < 0) { other++; err = errno; } while (hits <= i) usleep(100); while (waitpid(-1, 0, 0) >= 0 || errno == EINTR); close(p[0]); close(p[1]); close(q[0]); close(q[1]); close(l); }
      printf("%s%s, %s: %s\n", n[k], restart ? " with SA_RESTART" : "", data ? "data and a signal" : "a signal", k == 1 && data ? "the data or EINTR" : one == 30 ? "always the data" : other == 30 ? strerrorname_np(err) : "both"); fflush(stdout); } }
}
