// A TCP socket that has listened and was then `shutdown` (or let go with AF_UNSPEC) is as new: Linux lets it connect. snowglob
// refused that with EINVAL. And the way back: a socket whose connection was ended with AF_UNSPEC may listen. Issue #278.
// One line per case, which ends in what the turn itself said and, where it went on, in what the socket is good for afterwards.
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <poll.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>
static const char *r(int x) { return x < 0 ? strerrorname_np(errno) : "ok"; }
static struct sockaddr_in lo(int port) {
    struct sockaddr_in a = {.sin_family = AF_INET, .sin_port = htons(port)};
    a.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    return a;
}
static int port(int f) {
    struct sockaddr_in a; socklen_t l = sizeof a;
    return getsockname(f, (void *)&a, &l) ? -1 : ntohs(a.sin_port);
}
static int bound(void) {
    int f = socket(AF_INET, SOCK_STREAM, 0); struct sockaddr_in a = lo(0);
    return bind(f, (void *)&a, sizeof a) ? -1 : f;
}
// Not bound, bound to whatever port was free, or to one that the program named, which alone it keeps.
enum { NOT, ANY, NAMED };
static const char *how[] = {"not bound", "bound to any port", "bound to a port"};
static int sock(int b) {
    if (b == NOT) return socket(AF_INET, SOCK_STREAM, 0);
    int f = bound(); if (b == ANY) return f;
    struct sockaddr_in a = lo(port(f)); close(f); f = socket(AF_INET, SOCK_STREAM, 0);
    return bind(f, (void *)&a, sizeof a) ? -1 : f;
}
static const char *same(int a, int b) { return a == b ? "the same port" : "another port"; }
static int unspec(int f) { struct sockaddr a = {.sa_family = AF_UNSPEC}; return connect(f, &a, sizeof a); }
// Bytes go both ways.
static const char *talk(int a, int b) {
    char c = 0;
    if (send(a, "x", 1, MSG_NOSIGNAL) != 1 || recv(b, &c, 1, 0) != 1 || c != 'x') return "mute";
    if (send(b, "y", 1, MSG_NOSIGNAL) != 1 || recv(a, &c, 1, 0) != 1 || c != 'y') return "deaf";
    return "talks";
}
enum { RD, WR, RDWR, UNSPEC };
static const char *ends[] = {"SHUT_RD", "SHUT_WR", "SHUT_RDWR", "AF_UNSPEC"};
int main(void) {
    for (int nb = 0; nb < 2; nb++) for (int b = 0; b < 3; b++) for (int end = 0; end < 4; end++) for (int open = 0; open < 2; open++) {
        int l = bound(), to = port(l), f = sock(b);
        if (open) listen(l, 5); // otherwise the port is taken, and nobody listens
        if (listen(f, 1)) return 1;
        int was = port(f);
        if (end == UNSPEC ? unspec(f) : shutdown(f, end)) return 2;
        struct timeval t = {2, 0}; setsockopt(f, SOL_SOCKET, SO_RCVTIMEO, &t, sizeof t);
        struct sockaddr_in a = lo(to);
        printf("%s, %s, %s, port %s: ", nb ? "non-blocking" : "blocking", how[b], ends[end], open ? "open" : "closed");
        if (nb) fcntl(f, F_SETFL, O_NONBLOCK);
        int c = connect(f, (void *)&a, sizeof a), e = errno;
        // Whether a connection that doesn't wait is made at once depends on the moment.
        if (nb && (!c || e == EINPROGRESS)) {
            struct pollfd p = {f, POLLOUT}; poll(&p, 1, 2000);
            printf("under way, ");
            c = connect(f, (void *)&a, sizeof a); e = errno;
            fcntl(f, F_SETFL, 0);
        }
        errno = e; printf("%s", r(c));
        if (!c) {
            int s = accept(l, 0, 0); printf(", %s", talk(f, s));
            if (b) printf(", from %s", same(port(f), was));
            close(s);
        } else if (e == ECONNREFUSED) printf(", listen again: %s", r(listen(f, 1)));
        printf("\n");
        close(l); close(f);
    }
    for (int b = 0; b < 3; b++) for (int next = 0; next < 2; next++) {
        int l = bound(), f = sock(b); struct sockaddr_in a = lo(port(l)); socklen_t n = sizeof a;
        if (listen(l, 5) || connect(f, (void *)&a, sizeof a)) return 3;
        int s = accept(l, 0, 0), was = port(f); unspec(f);
        getsockname(f, (void *)&a, &n);
        printf("connected, %s, AF_UNSPEC: %s, %s; ", how[b], inet_ntoa(a.sin_addr), same(port(f), was));
        if (next) {
            a = lo(0); int x = bind(f, (void *)&a, sizeof a); printf("bind: %s, %s\n", r(x), same(port(f), was));
        } else {
            int x = listen(f, 1); printf("listen: %s", r(x));
            if (!x) {
                int g = socket(AF_INET, SOCK_STREAM, 0); a = lo(port(f));
                if (b) printf(" at %s", same(port(f), was));
                printf(", a client: %s", r(connect(g, (void *)&a, sizeof a)));
                int h = accept(f, 0, 0); printf(", %s", talk(g, h)); close(g); close(h);
            }
            printf("\n");
        }
        close(l); close(s); close(f);
    }
    return 0;
}
