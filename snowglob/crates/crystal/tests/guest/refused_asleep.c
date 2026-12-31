// A sleeps for room in B's queue, B takes A for its partner, then a send of B is refused for C's full queue. That is news of B's own
// send buffer, none for who waits for room in B's queue: as on Linux, A sleeps on until B reads. Run here and on Linux.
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
static int n; static char b[16];
struct k { int f; struct sockaddr_un a; };
static struct k mk(void) {
    struct k k = {socket(AF_UNIX, SOCK_DGRAM, 0), {AF_UNIX}};
    sprintf(k.a.sun_path + 1, "refused_asleep%d", n++); bind(k.f, (void *)&k.a, sizeof k.a); return k; }
static long to(int f, struct k *t) { long r = sendto(f, b, 1, MSG_DONTWAIT, (void *)&t->a, sizeof t->a); return r < 0 ? -errno : r; }
// Until a socket that has sent nothing yet is refused too: a sender's own buffer ends before a long queue does (systemd sets 512).
static void fill(struct k *t) { for (int got = 1; got;) { int f = socket(AF_UNIX, SOCK_DGRAM, 0); got = 0; while (to(f, t) == 1) got = 1; } }
static struct { int f, how; struct k *t; volatile int done; } W;
static void *go(void *p) {
    struct pollfd q = {W.f, POLLOUT}; struct epoll_event v = {.events = EPOLLOUT | EPOLLET};
    if (W.how == 0) send(W.f, "w", 1, 0);
    if (W.how == 1) sendto(W.f, "w", 1, 0, (void *)&W.t->a, sizeof W.t->a);
    if (W.how == 2) poll(&q, 1, -1);
    if (W.how == 3) { int e = epoll_create1(0); epoll_ctl(e, EPOLL_CTL_ADD, W.f, &v); epoll_wait(e, &v, 1, -1); }
    W.done = 1; return p; }
int main(void) {
    static const char *how[] = {"send", "sendto", "poll", "epoll"};
    for (int i = 0; i < 4; i++) {
        struct k A = mk(), B = mk(), C = mk(); fill(&B); fill(&C); connect(A.f, (void *)&B.a, sizeof B.a);
        W.f = A.f; W.how = i; W.t = &B; W.done = 0; pthread_t t; pthread_create(&t, 0, go, 0); usleep(100000); int first = W.done;
        connect(B.f, (void *)&A.a, sizeof A.a); usleep(100000); int joined = W.done;
        long r = to(B.f, &C); usleep(150000); int refused = W.done;
        recv(B.f, b, sizeof b, MSG_DONTWAIT); usleep(150000);
        printf("%s: refused %ld; awake at first %d, after connect %d, after refusal %d, after read %d\n", how[i], r, first, joined, refused, W.done);
        fflush(stdout);
        if (!W.done) pthread_cancel(t);
        pthread_join(t, 0); close(A.f); close(B.f); close(C.f); }
    return 0; }
