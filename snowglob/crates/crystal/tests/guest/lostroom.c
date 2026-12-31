// A thread sleeps in an edge-triggered epoll_wait for room of a datagram socket that gets its partner only meanwhile. The partner's queue
// is full, a send says EAGAIN, the partner reads: the sleeper has to hear of the room. With "own", the socket reads a message of its own
// queue before it sends. Run here and on Linux.
#define _GNU_SOURCE
#include <errno.h>
#include <poll.h>
#include <pthread.h>
#include <stdio.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>
static struct sockaddr_un R = {AF_UNIX, "\0lostroom-r"}, S = {AF_UNIX, "\0lostroom-s"};
#define LEN (2 + 11)
static int s, r, e; static volatile int done; static char b[64];
static void *ep(void *p) { struct epoll_event v; if (epoll_wait(e, &v, 1, -1) == 1) done = v.events; return p; }
// Until a socket that has sent nothing yet is refused too: a sender's own buffer ends before a long queue does (systemd sets 512).
static void fill(void) {
  for (int got = 1; got;) {
    int f = socket(AF_UNIX, SOCK_DGRAM, 0); got = 0;
    while (sendto(f, "x", 1, MSG_DONTWAIT, (void *)&R, LEN) == 1) got = 1; } }
static void one(int own, int reads) {
  int o = socket(AF_UNIX, SOCK_DGRAM, 0); r = socket(AF_UNIX, SOCK_DGRAM, 0); s = socket(AF_UNIX, SOCK_DGRAM, 0); done = 0;
  bind(r, (void *)&R, LEN); bind(s, (void *)&S, LEN); fill();
  sendto(o, "hello", 5, 0, (void *)&S, LEN);
  struct epoll_event v = {.events = EPOLLOUT | EPOLLET}; e = epoll_create1(0); epoll_ctl(e, EPOLL_CTL_ADD, s, &v); epoll_wait(e, &v, 1, 0);
  pthread_t t; pthread_create(&t, 0, ep, 0); usleep(100000);
  int c = connect(s, (void *)&R, LEN); usleep(50000);
  if (own) recv(s, b, 64, 0); usleep(50000);
  long n = send(s, "y", 1, MSG_DONTWAIT); int en = errno; usleep(50000); int before = done;
  for (int i = 0; i < reads; i++) recv(r, b, 64, MSG_DONTWAIT);
  usleep(300000); printf("own read %d, partner reads %2d: connect %d, send %s, sleeper before %d, after %s\n", own, reads, c, n < 0 ? strerrorname_np(en) : "went", before, done ? "back" : "ASLEEP");
  fflush(stdout); if (!done) pthread_cancel(t); else pthread_join(t, 0); close(s); close(r); close(o); close(e); }
int main() { one(0, 1); one(0, 11); one(1, 1); one(1, 11); return 0; }
