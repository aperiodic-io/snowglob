// TCP over 127.0.0.1: port assignment, echo, half close, refused, reset, EADDRINUSE, options, names
#include "t.h"
#include <arpa/inet.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <sys/ioctl.h>
#include <sys/socket.h>
static struct sockaddr_in lo(int port) { return (struct sockaddr_in){.sin_family = AF_INET, .sin_port = htons(port), .sin_addr.s_addr = htonl(INADDR_LOOPBACK)}; }
int main(void) {
    char b[1024]; signal(SIGPIPE, SIG_IGN); struct sockaddr_in a = lo(0), g, h; socklen_t l = sizeof g; int L = MUST(socket(AF_INET, SOCK_STREAM, 0)), one = 1; R(setsockopt(L, SOL_SOCKET, SO_REUSEADDR, &one, sizeof one)); R(bind(L, (void *)&a, sizeof a)); R(listen(L, 16)); R(getsockname(L, (void *)&g, &l)); int port = ntohs(g.sin_port); OK(port > 1023); out("%s\n", inet_ntoa(g.sin_addr));
    a = lo(port); int o = MUST(socket(AF_INET, SOCK_STREAM, 0)); R(bind(o, (void *)&a, sizeof a)); close(o); pid_t p = MUST(fork()); if (!p) { int c = MUST(accept(L, 0, 0)), n; while ((n = read(c, b, sizeof b)) > 0) wr(c, b, n); wr(c, "bye", 3); close(c); _exit(0); }
    int c = MUST(socket(AF_INET, SOCK_STREAM, 0)); R(connect(c, (void *)&a, sizeof a)); R(connect(c, (void *)&a, sizeof a)); l = sizeof g; getsockname(c, (void *)&g, &l); l = sizeof h; R(getpeername(c, (void *)&h, &l)); OK(ntohs(h.sin_port) == port); OK(g.sin_port != h.sin_port); R(setsockopt(c, IPPROTO_TCP, TCP_NODELAY, &one, sizeof one)); int v = 0; l = sizeof v; R(getsockopt(c, IPPROTO_TCP, TCP_NODELAY, &v, &l)); R(v != 0);
    long sum = 0, got = 0; pid_t w = MUST(fork()); if (!w) { char d[1000]; for (int i = 0; i < 1000; i++) d[i] = i; for (int i = 0; i < 300; i++) wr(c, d, 1000); shutdown(c, SHUT_WR); _exit(0); } char tail[4] = {0}; long n; while ((n = read(c, b, sizeof b)) > 0) for (int i = 0; i < n; i++, got++) if (got < 300000) sum += (unsigned char)b[i]; else tail[(got - 300000) & 3] = b[i]; R(got); R(sum); out("%.3s\n", tail); reap("sender", w); reap("server", p); close(c);
    c = MUST(socket(AF_INET, SOCK_STREAM, 0)); MUST(connect(c, (void *)&a, sizeof a)); int s = MUST(accept(L, 0, 0)); wr(c, "xyz", 3); ms(20); R(ioctl(s, FIONREAD, &v)); R(v); R(recv(s, b, 2, MSG_PEEK | MSG_WAITALL)); struct linger li = {1, 0}; R(setsockopt(c, SOL_SOCKET, SO_LINGER, &li, sizeof li)); R(read(s, b, 9)); close(c); ms(20); R(read(s, b, 1)); R(read(s, b, 1)); R(write(s, "x", 1)); close(s);
    c = MUST(socket(AF_INET, SOCK_STREAM | SOCK_NONBLOCK, 0)); v = connect(c, (void *)&a, sizeof a); OK(v == 0 || errno == EINPROGRESS); s = MUST(accept(L, 0, 0)); R(read(c, b, 1)); l = sizeof v; R(getsockopt(c, SOL_SOCKET, SO_ERROR, &v, &l)); R(v); close(L); close(s); ms(20); R(read(c, b, 1)); c = MUST(socket(AF_INET, SOCK_STREAM, 0)); R(connect(c, (void *)&a, sizeof a)); R(write(c, "x", 1)); R(read(c, b, 1)); R(shutdown(c, SHUT_RDWR)); R(shutdown(0, 0));
    struct timeval tv = {0, 20000}; int q[2]; MUST(socketpair(AF_UNIX, SOCK_STREAM, 0, q)); R(setsockopt(q[0], SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof tv)); R(read(q[0], b, 1)); R(socket(AF_INET, 77, 0)); R(socket(99, SOCK_STREAM, 0)); R(setsockopt(c, SOL_SOCKET, 9999, &one, sizeof one)); a = lo(80); a.sin_addr.s_addr = htonl(0x08080808); R(connect(c, (void *)&a, sizeof a)); R(bind(c, (void *)&a, sizeof a));
    return 0;
}
