#include "t.h"
static const char *err(void) {
    switch (errno) {
#define E(x) case x: return #x
        E(ENETUNREACH); E(EACCES); E(ECONNREFUSED); E(ETIMEDOUT); E(EHOSTUNREACH); E(EINPROGRESS); E(EALREADY); E(EISCONN);
        E(EAGAIN); E(ENOTCONN); E(ECONNRESET); E(EPIPE);
    }
    return "?";
}
static void say(const char *what, long r) { printf("%s %s\n", what, r < 0 ? err() : "ok"); }
static struct sockaddr_in at(const char *ip, int port) { struct sockaddr_in a = {AF_INET, htons(port)}; inet_pton(AF_INET, ip, &a.sin_addr); return a; }
static void rd(int s) { char b[100]; long n = read(s, b, 99); if (n > 0) printf("read %.*s\n", (int)n, b); else if (n == 0) puts("read 0"); else say("read", n); }
static void so_error(int s) { int e = 0; socklen_t l = 4; getsockopt(s, SOL_SOCKET, SO_ERROR, &e, &l); errno = e; printf("SO_ERROR %s\n", e ? err() : "0"); }
static void pl(int s) {
    struct pollfd p = {s, POLLIN | POLLOUT | POLLRDHUP}; poll(&p, 1, -1);
    printf("poll%s%s%s%s%s\n", p.revents & POLLIN ? " IN" : "", p.revents & POLLOUT ? " OUT" : "", p.revents & POLLERR ? " ERR" : "", p.revents & POLLHUP ? " HUP" : "", p.revents & POLLRDHUP ? " RDHUP" : "");
}
int main(int argc, char **argv) {
    char *w = argv[1], b[1000]; struct sockaddr_in a = at("198.18.0.1", 443), x; socklen_t l = sizeof x;
    setvbuf(stdout, 0, _IOLBF, 0);
    if (!strcmp(w, "dns")) {
        int s = socket(AF_INET, SOCK_DGRAM, 0); long r = connect(s, (void *)&a, sizeof a); getsockname(s, (void *)&x, &l);
        printf("udp connect 198.18.0.1 %s self %s\n", r ? err() : "ok", inet_ntoa(x.sin_addr));
        a = at("8.8.8.8", 53); say("udp connect 8.8.8.8", connect(s, (void *)&a, sizeof a)); close(s);
        s = socket(AF_INET, SOCK_DGRAM, 0);
        a = at("198.18.0.1", 443); say("send 198.18.0.1:443", sendto(s, "x", 1, 0, (void *)&a, sizeof a));
        a = at("10.0.2.3", 54); say("send 10.0.2.3:54", sendto(s, "x", 1, 0, (void *)&a, sizeof a));
        a = at("10.0.2.3", 53); say("send 600 bytes", sendto(s, b, 600, 0, (void *)&a, sizeof a));
        sendto(s, "question", 8, 0, (void *)&a, sizeof a);
        l = sizeof x; long n = recvfrom(s, b, 100, 0, (void *)&x, &l); printf("%.*s from %s:%d\n", (int)n, b, inet_ntoa(x.sin_addr), ntohs(x.sin_port));
        say("recv", recv(s, b, 100, MSG_DONTWAIT));
        return 0;
    }
    int nb = !strcmp(w, "poll") || !strcmp(w, "giveup"), s = socket(AF_INET, SOCK_STREAM | (nb ? SOCK_NONBLOCK : 0), 0);
    long r = connect(s, (void *)&a, sizeof a);
    say("connect", r);
    if (nb) {
        if (!strcmp(w, "giveup")) { close(s); return 0; }
        say("connect", connect(s, (void *)&a, sizeof a)); say("send", send(s, "x", 1, 0)); so_error(s); say("peer", getpeername(s, (void *)&x, &l));
        pl(s); int e = 0; l = 4; getsockopt(s, SOL_SOCKET, SO_ERROR, &e, &l); errno = e; printf("SO_ERROR %s\n", e ? err() : "0");
        if (!e) { say("connect", connect(s, (void *)&a, sizeof a)); say("connect", connect(s, (void *)&a, sizeof a)); }
        return 0;
    }
    if (r) return 0;
    if (!strcmp(w, "reader")) {
        puts("waiting"); long n = read(s, b, 99);
        if (n > 0) { printf("read %.*s\n", (int)n, b); rd(s); } else say("read", n);
        pl(s); rd(s); say("send", send(s, "x", 1, MSG_NOSIGNAL)); return 0;
    }
    if (!strcmp(w, "writer")) { sleep(1); pl(s); say("send", send(s, "x", 1, MSG_NOSIGNAL)); say("send", send(s, "x", 1, MSG_NOSIGNAL)); return 0; }
    getpeername(s, (void *)&x, &l); printf("peer %s:%d\n", inet_ntoa(x.sin_addr), ntohs(x.sin_port));
    l = sizeof x; getsockname(s, (void *)&x, &l); printf("self %s\n", inet_ntoa(x.sin_addr));
    write(s, "hello", 5); rd(s); rd(s); close(s);
}
