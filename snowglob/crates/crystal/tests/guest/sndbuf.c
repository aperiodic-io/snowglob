// SO_SNDBUF and SO_RCVBUF as on Linux, checked by `a_send_buffer_is_told_as_it_is_given` (abi.rs).
// Lines that begin with "set" or "room" are compared with Linux: what getsockopt says after a size is set on an AF_UNIX stream and on a
// TCP connection (Linux doubles it, for its overhead, up to twice net.core.wmem_max or rmem_max, 212992 on the hosts we compare on,
// and gives at least 4608 or 2304), and whether a larger send buffer lets more through on a full stream
// (tests/upstream: gVisor's IncreasedSocketSendBufUnblocksWrites). Lines that begin with "took" are ours alone: a stream doesn't take
// more before EAGAIN than about half of what is told, as on Linux, before and after a larger one is asked for.
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <limits.h>
#include <netinet/in.h>
#include <stdio.h>
#include <sys/socket.h>
#include <unistd.h>
static int fill(int s) {
    static char b[4096];
    int n = 0, r;
    while ((r = send(s, b, sizeof b, MSG_DONTWAIT)) > 0) n += r;
    return n;
}
/* A connected pair: AF_UNIX stream, or TCP over loopback. */
static int pair(int tcp, int sv[2]) {
    if (!tcp) return socketpair(AF_UNIX, SOCK_STREAM, 0, sv);
    int l = socket(AF_INET, SOCK_STREAM, 0);
    struct sockaddr_in a = {AF_INET, 0, {htonl(INADDR_LOOPBACK)}};
    socklen_t al = sizeof a;
    if (l < 0 || bind(l, (void *)&a, al) || listen(l, 1) || getsockname(l, (void *)&a, &al)) return -1;
    sv[0] = socket(AF_INET, SOCK_STREAM, 0);
    if (sv[0] < 0 || connect(sv[0], (void *)&a, al)) return -1;
    sv[1] = accept(l, 0, 0);
    close(l);
    return sv[1] < 0 ? -1 : 0;
}
static int get(int s, int o) {
    int v = -1;
    socklen_t l = sizeof v;
    getsockopt(s, SOL_SOCKET, o, &v, &l);
    return v;
}
int main(void) {
    static const int sizes[] = {0, 1, 1000, 1152, 2304, 2305, 4608, 65536, 106496, 212991, 212992, 212993, 425984, 1 << 22, INT_MAX, -1};
    const char *kind[] = {"unix", "tcp"};
    for (int tcp = 0; tcp < 2; tcp++)
        for (int o = 0; o < 2; o++)
            for (unsigned i = 0; i < sizeof sizes / sizeof *sizes; i++) {
                int sv[2];
                if (pair(tcp, sv)) { printf("no pair %d\n", errno); return 1; }
                int opt = o ? SO_RCVBUF : SO_SNDBUF, v = sizes[i];
                int r = setsockopt(sv[0], SOL_SOCKET, opt, &v, sizeof v);
                printf("set %s %s %d: %d, told %d\n", kind[tcp], o ? "SO_RCVBUF" : "SO_SNDBUF", v, r, get(sv[0], opt));
                close(sv[0]);
                close(sv[1]);
            }
    for (int tcp = 0; tcp < 2; tcp++) {
        int sv[2];
        if (pair(tcp, sv)) { printf("no pair %d\n", errno); return 1; }
        /* TCP's own buffer grows by itself on Linux (net.ipv4.tcp_wmem) up to more than may be set: it starts from a size set. */
        int small = 16384;
        if (tcp) setsockopt(sv[0], SOL_SOCKET, SO_SNDBUF, &small, sizeof small);
        int told = get(sv[0], SO_SNDBUF), wrote = fill(sv[0]);
        printf("took %s: told %d, took %d\n", kind[tcp], told, wrote);
        int more = 4 * 212992;
        setsockopt(sv[0], SOL_SOCKET, SO_SNDBUF, &more, sizeof more);
        told = get(sv[0], SO_SNDBUF);
        int again = fill(sv[0]);
        printf("took %s after asking for %d: told %d, took %d\n", kind[tcp], more, told, wrote + again);
        printf("room %s: a larger send buffer lets more through: %s\n", kind[tcp], again > 0 ? "yes" : "no");
        close(sv[0]);
        close(sv[1]);
    }
    return 0;
}
