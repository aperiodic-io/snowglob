// wake ROUNDS: two processes on a socket pair, each asleep in poll until the other has written: a number goes there and comes back plus one.
// Prints ns for one round and how many answers were wrong.
#include <poll.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
static long now(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec * 1000000000L + t.tv_nsec; }
static int get(int fd, long *v) { struct pollfd p = {fd, POLLIN, 0}; return poll(&p, 1, 5000) == 1 && read(fd, v, 8) == 8; }
int main(int c, char **a) {
  long n = atol(a[1]), v, bad = 0; int s[2];
  if (socketpair(AF_UNIX, SOCK_STREAM, 0, s)) return 1;
  if (!fork()) { close(s[0]); while (get(s[1], &v)) { v++; if (write(s[1], &v, 8) != 8) break; } _exit(0); }
  close(s[1]);
  long t = 0;
  for (long i = -1000; i < n; i++) {  // The first ones warm up.
    if (i == 0) t = now();
    long x = i * 2;
    if (write(s[0], &x, 8) != 8 || !get(s[0], &v)) { printf("nothing came back\n"); return 1; }
    bad += v != x + 1;
  }
  t = now() - t; close(s[0]); wait(0);
  printf("wake %ld ns, %ld wrong\n", t / n, bad); return bad != 0;
}
