// A UDP socket on [::] serves IPv4 too: Consul's DNS, and every Go program that listens on ":port". What must come out is written here, by ipv6(7) and Linux' source: the host the tests were recorded on has no IPv6.
#include <arpa/inet.h>
#include <errno.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <unistd.h>
static int bad;
#define CHECK(n, c) do { errno = 0; int k_ = (c); printf("%s %s\n", k_ ? "ok  " : "FAIL", n); fflush(stdout); bad += !k_; } while (0)
typedef struct sockaddr_storage A;
static socklen_t mk(A *a, int fam, const char *ip, int port) { memset(a, 0, sizeof *a); struct sockaddr_in *i = (void *)a; struct sockaddr_in6 *j = (void *)a; a->ss_family = fam; i->sin_port = htons(port); inet_pton(fam, ip, fam == AF_INET ? (void *)&i->sin_addr : (void *)&j->sin6_addr); return fam == AF_INET ? sizeof *i : sizeof *j; }
static int is(A *a, int fam, const char *ip, int port) { A b; mk(&b, fam, ip, port); struct sockaddr_in6 *x = (void *)a, *y = (void *)&b; return a->ss_family == fam && x->sin6_port == y->sin6_port && (fam == AF_INET ? ((struct sockaddr_in *)a)->sin_addr.s_addr == ((struct sockaddr_in *)&b)->sin_addr.s_addr : !memcmp(&x->sin6_addr, &y->sin6_addr, 16)); }
static int udp(int fam, const char *ip, int port, int only) { int s = socket(fam, SOCK_DGRAM, 0); struct timeval t = {0, 300000}; setsockopt(s, SOL_SOCKET, SO_RCVTIMEO, &t, sizeof t); if (only >= 0) setsockopt(s, IPPROTO_IPV6, IPV6_V6ONLY, &only, 4); A a; socklen_t l = mk(&a, fam, ip, port); if (bind(s, (void *)&a, l)) { int e = errno; close(s); errno = e; return -1; } return s; }
static int port(int s) { A a; socklen_t l = sizeof a; getsockname(s, (void *)&a, &l); return ntohs(((struct sockaddr_in *)&a)->sin_port); }
static int from(int s, int fam, const char *ip, int port) { char b[9]; A a; socklen_t l = sizeof a; return recvfrom(s, b, 9, 0, (void *)&a, &l) == 2 && is(&a, fam, ip, port) && l == (fam == AF_INET ? sizeof(struct sockaddr_in) : sizeof(struct sockaddr_in6)); }
static int say(int s, int fam, const char *ip, int port) { A a; socklen_t l = mk(&a, fam, ip, port); return sendto(s, "hi", 2, 0, (void *)&a, l) == 2; }
static int msg(int s, A *a, socklen_t l) { struct iovec v = {"hi", 2}; struct msghdr m = {a, l, &v, 1}; return sendmsg(s, &m, 0) == 2; }
#define M "::ffff:127.0.0.1"
int main(void) {
  A a; socklen_t l; int s = udp(AF_INET6, "::", 0, 0), p = port(s), c = udp(AF_INET, "127.0.0.1", 0, -1), q = port(c), d;
  CHECK("asked by IPv4: sender is mapped", say(c, AF_INET, "127.0.0.1", p) && from(s, AF_INET6, M, q));
  CHECK("answer by sendto", say(s, AF_INET6, M, q) && from(c, AF_INET, "127.0.0.1", p));
  l = mk(&a, AF_INET6, M, q); CHECK("answer by sendmsg", msg(s, &a, l) && from(c, AF_INET, "127.0.0.1", p));
  d = udp(AF_INET6, "::", 0, 0); CHECK("connected: name and partner are mapped", !connect(d, (void *)&a, l) && !getpeername(d, (void *)&a, (l = sizeof a, &l)) && is(&a, AF_INET6, M, q) && !getsockname(d, (void *)&a, (l = sizeof a, &l)) && is(&a, AF_INET6, M, port(d)));
  CHECK("connected: send", send(d, "hi", 2, 0) == 2 && from(c, AF_INET, "127.0.0.1", port(d)));
  CHECK("connected: sendmsg without address", msg(d, 0, 0) && from(c, AF_INET, "127.0.0.1", port(d)));
  CHECK("connected: hears its partner alone", say(c, AF_INET, "127.0.0.1", port(d)) && from(d, AF_INET6, M, q) && say(s, AF_INET6, M, port(d)) && !from(d, AF_INET6, M, p));
  int e = udp(AF_INET6, "::1", 0, -1); CHECK("asked by IPv6", say(e, AF_INET6, "::1", p) && from(s, AF_INET6, "::1", port(e)) && say(s, AF_INET6, "::1", port(e)) && from(e, AF_INET6, "::1", p));
  l = mk(&a, AF_INET, "127.0.0.1", p); CHECK("a connected IPv4 client gets its answer", !connect(c, (void *)&a, l) && send(c, "hi", 2, 0) == 2 && from(s, AF_INET6, M, q) && say(s, AF_INET6, M, q) && recv(c, &a, 9, 0) == 2);
  CHECK("the port is taken for IPv4 too", udp(AF_INET, "0.0.0.0", p, -1) == -1 && errno == EADDRINUSE);
  int o = udp(AF_INET6, "::", 0, 1), r = port(o), f = udp(AF_INET, "0.0.0.0", r, -1), g = udp(AF_INET, "127.0.0.1", 0, -1);
  CHECK("V6ONLY: IPv4 has the port to itself", f >= 0 && say(g, AF_INET, "127.0.0.1", r) && from(f, AF_INET, "127.0.0.1", port(g)) && !from(o, AF_INET6, M, port(g)));
  close(f); CHECK("V6ONLY: IPv4 finds nobody", say(g, AF_INET, "127.0.0.1", r) && !from(o, AF_INET6, M, port(g)));
  CHECK("V6ONLY: nothing goes to a mapped address", !say(o, AF_INET6, M, q) && errno == ENETUNREACH);
  CHECK("V6ONLY: IPv6 is served", say(e, AF_INET6, "::1", r) && from(o, AF_INET6, "::1", port(e)));
  return bad != 0;
}
