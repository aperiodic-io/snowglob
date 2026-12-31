// A datagram socket's queue is full of messages it sent to itself, and another socket waits for room in it: in `sendto`,
// in `poll` or in an edge-triggered epoll. One read makes room, and they have to hear of it, although the reader is also
// the sender of what was read: a wake lost here leaves them asleep for good. Run here and on Linux.
#define _GNU_SOURCE
#include <poll.h>
#include <signal.h>
#include <stddef.h>
#include <stdio.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <unistd.h>
static char m[8000];
static struct sockaddr_un name = {AF_UNIX, "\0queue_room"};
#define LEN (offsetof(struct sockaddr_un, sun_path) + 11)
enum { SEND, POLL, EPOLL };
static void one(int how, const char *what) {
    int a = socket(AF_UNIX, SOCK_DGRAM, 0), b = socket(AF_UNIX, SOCK_DGRAM, 0), n = 0, e = epoll_create1(0);
    bind(a, (void *)&name, LEN);
    // A queue of more than 10 messages is full for others, so one read from 11 makes room.
    while (n < 11 && sendto(a, m, sizeof m, MSG_DONTWAIT, (void *)&name, LEN) == sizeof m) n++;
    connect(b, (void *)&name, LEN);
    struct epoll_event on = {.events = EPOLLOUT | EPOLLET}, got;
    epoll_ctl(e, EPOLL_CTL_ADD, b, &on);
    int before = epoll_wait(e, &got, 1, 0);
    fflush(stdout);
    pid_t p = fork();
    if (!p) {
        struct pollfd q = {b, POLLOUT, 0};
        if (how == SEND) _exit(sendto(b, m, 5, 0, (void *)&name, LEN) != 5);
        if (how == POLL) _exit(poll(&q, 1, -1) != 1);
        _exit(epoll_wait(e, &got, 1, -1) != 1);
    }
    usleep(100000);
    int st = -1, early = waitpid(p, 0, WNOHANG) != 0;
    recv(a, m, sizeof m, 0);
    int gone = 0;
    for (int i = 0; i < 200 && !(gone = waitpid(p, &st, WNOHANG) == p); i++) usleep(5000);
    printf("%s: queued %d, before %d %s, after one read %s %d\n", what, n, before, early ? "back" : "asleep",
           gone ? "back" : "asleep", gone ? st : 0);
    // Whoever still sleeps is ended here, so that the other cases are seen too.
    if (!gone) kill(p, 9), waitpid(p, 0, 0);
    close(a), close(b), close(e);
}
int main(void) {
    one(SEND, "sendto");
    one(POLL, "poll");
    one(EPOLL, "epoll");
    return 0;
}
