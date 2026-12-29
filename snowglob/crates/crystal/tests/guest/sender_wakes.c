// A sender that waits for room in its buffer goes on when the buffer is down to a quarter, not at the first message that is
// taken (Linux: unix_write_space). An edge-triggered epoll is told then and not before. Run here and on Linux.
#define _GNU_SOURCE
#include <stdio.h>
#include <sys/epoll.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <unistd.h>
static void one(int type, const char *name) {
    int s[2], size = 4096; char m[1000] = {0};
    socketpair(AF_UNIX, type, 0, s);
    setsockopt(s[0], SOL_SOCKET, SO_SNDBUF, &size, sizeof size);
    int e = epoll_create1(0); struct epoll_event on = {.events = EPOLLOUT | EPOLLET}, got;
    epoll_ctl(e, EPOLL_CTL_ADD, s[0], &on);
    epoll_wait(e, &got, 1, 0);
    int n = 0;
    send(s[0], m, 0, MSG_DONTWAIT), n++;
    while (send(s[0], m, 500, MSG_DONTWAIT) == 500) n++;
    pid_t p = fork();
    if (!p) _exit(send(s[0], m, 100, 0) != 100);
    usleep(100000);
    recv(s[1], m, sizeof m, 0), n--;
    usleep(100000);
    printf("%s: one taken, sender %s, events %d\n", name, waitpid(p, 0, WNOHANG) ? "went on" : "waits", epoll_wait(e, &got, 1, 0));
    while (n--) recv(s[1], m, sizeof m, 0);
    int st = -1; waitpid(p, &st, 0);
    printf("%s: all taken, sender sent %d, events %d\n", name, st == 0, epoll_wait(e, &got, 1, 0));
    close(s[0]), close(s[1]), close(e);
}
int main(void) {
    one(SOCK_SEQPACKET, "seqpacket");
    one(SOCK_DGRAM, "datagram");
    return 0;
}
