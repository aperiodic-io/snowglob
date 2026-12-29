// Groups of receivers: multicast within the machine (Hazelcast, mDNS, SSDP, JGroups), and the groups of netlink (.NET's NetworkChange, avahi). Also how a list over netlink ends.
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <linux/netlink.h>
#include <linux/rtnetlink.h>
#include <net/if.h>
#include <netinet/in.h>
#include <poll.h>
#include <stdio.h>
#include <string.h>
#include <sched.h>
#include <sys/ioctl.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <unistd.h>
static const char *G = "224.2.2.3", *ETH = "10.0.2.15";
static void say(const char *what, long r) { if (r < 0) printf("%s: %s\n", what, strerrorname_np(errno)); else printf("%s: %ld\n", what, r); fflush(stdout); }
static struct sockaddr_in in4(const char *a, int p) { struct sockaddr_in s = {AF_INET, htons(p)}; inet_pton(AF_INET, a, &s.sin_addr); return s; }
static int port(int s) { struct sockaddr_in6 a; socklen_t l = sizeof a; getsockname(s, (void *)&a, &l); return ntohs(((struct sockaddr_in *)&a)->sin_port); }
static int on(int s, int l, int n, int v) { return setsockopt(s, l, n, &v, 4); }
static int udp(const char *at, int p) {
  int s = socket(AF_INET, SOCK_DGRAM, 0); on(s, SOL_SOCKET, SO_REUSEADDR, 1); on(s, 0, IP_PKTINFO, 1); on(s, 0, IP_RECVTTL, 1);
  struct sockaddr_in a = in4(at, p); if (bind(s, (void *)&a, sizeof a)) say("bind", -1); return s;
}
static int member(int s, int how, const char *g, const char *at, int dev) { struct ip_mreqn m = {0}; inet_pton(AF_INET, g, &m.imr_multiaddr); inet_pton(AF_INET, at, &m.imr_address); m.imr_ifindex = dev; return setsockopt(s, 0, how, &m, dev < 0 ? 8 : 12); }
static int go(int s, const char *a, int p, const char *d) { struct sockaddr_in t = in4(a, p); return sendto(s, d, strlen(d), 0, (void *)&t, sizeof t); }
// What a socket got: the bytes, from where, and what the header said.
static void heard(const char *who, int s) {
  char b[99], c[200], x[50], y[50]; int none = 1;
  for (;;) {
    struct sockaddr_storage f = {0}; struct iovec v = {b, 98}; struct msghdr m = {&f, sizeof f, &v, 1, c, sizeof c}; int n = recvmsg(s, &m, MSG_DONTWAIT); if (n < 0) { if (errno != EAGAIN) { say(who, -1); none = 0; } break; }
    b[n] = 0; none = 0;
    if (f.ss_family == AF_INET) inet_ntop(AF_INET, &((struct sockaddr_in *)&f)->sin_addr, x, 50); else inet_ntop(AF_INET6, &((struct sockaddr_in6 *)&f)->sin6_addr, x, 50);
    printf("  %s: '%s' from %s", who, b, x);
    for (struct cmsghdr *h = CMSG_FIRSTHDR(&m); h; h = CMSG_NXTHDR(&m, h)) {
      if (h->cmsg_level == 0 && h->cmsg_type == IP_PKTINFO) { struct in_pktinfo *p = (void *)CMSG_DATA(h); char d[20] = "?"; if_indextoname(p->ipi_ifindex, d); printf(" to %s by %s", inet_ntop(AF_INET, &p->ipi_addr, y, 50), d); }
      if (h->cmsg_level == 0 && h->cmsg_type == IP_TTL) printf(" ttl %d", *(int *)CMSG_DATA(h));
    }
    printf("\n");
  }
  if (none) printf("  %s: nothing\n", who); fflush(stdout);
}
static void lists(void) {
  for (int ty = 18; ty <= 22; ty += 4) {
    int s = socket(AF_NETLINK, SOCK_RAW, 0), end = 0; struct { struct nlmsghdr h; struct rtgenmsg g; char p[3]; } q = {{sizeof q, ty, 0x301, 7, 0}, {0}}; static char b[32768]; send(s, &q, sizeof q, 0);
    printf("list %d:", ty);
    while (!end) { struct pollfd p = {s, POLLIN}; if (poll(&p, 1, 1000) < 1) break; int n = recv(s, b, sizeof b, 0), some = 0; for (struct nlmsghdr *h = (void *)b; NLMSG_OK(h, n); h = NLMSG_NEXT(h, n)) { if (h->nlmsg_type == NLMSG_DONE) end = 1, printf(some ? " end with entries" : " end alone, length %d", h->nlmsg_len); else some = 1; } if (some) printf(" entries;"); }
    printf(end ? "\n" : " never ends\n"); close(s);
  }
}
static void members(int s) { unsigned m[8]; memset(m, 0xee, sizeof m); socklen_t l = sizeof m; int r = getsockopt(s, 270, 9, m, &l); if (r) return say("  members", -1); printf("  members, length %d:", l); for (unsigned i = 0; i * 4 < l && i < 8; i++) printf(" %x", m[i]); struct sockaddr_nl a; l = sizeof a; getsockname(s, (void *)&a, &l); printf("; its name says %x\n", a.nl_groups); fflush(stdout); }
static void watch(void) {
  int s = socket(AF_NETLINK, SOCK_RAW, 0); members(s); struct sockaddr_nl a = {AF_NETLINK, 0, 0, 0x111}; say("bind to groups", bind(s, (void *)&a, sizeof a)); members(s);
  say("join 9", on(s, 270, 1, 9)); say("join 9 again", on(s, 270, 1, 9)); say("leave 5", on(s, 270, 2, 5)); say("leave 7, not joined", on(s, 270, 2, 7)); say("join 34", on(s, 270, 1, 34)); members(s);
  say("join 0", on(s, 270, 1, 0)); say("join 4000", on(s, 270, 1, 4000)); say("leave 0", on(s, 270, 2, 0)); a.nl_groups = 1; say("bind again to others", bind(s, (void *)&a, sizeof a)); members(s); a.nl_groups = 0; say("and to none", bind(s, (void *)&a, sizeof a)); members(s);
  char b[99]; say("nothing comes", recv(s, b, 99, MSG_DONTWAIT)); close(s);
  s = socket(AF_NETLINK, SOCK_RAW, 0); say("a member first", on(s, 270, 1, 1)); members(s); char w[3]; socklen_t l = 3; say("a list with little room", getsockopt(s, 270, 9, w, &l)); printf("  length %d\n", l); close(s);
}
// IPv4 groups on an IPv6 socket. What must come is written by hand, in check.sh: the recording host has no IPv6.
static int six(void) { int a = socket(AF_INET6, SOCK_DGRAM, 0); struct sockaddr_in6 x = {AF_INET6}; on(a, 41, IPV6_V6ONLY, 0); bind(a, (void *)&x, sizeof x); say("join an IPv4 group", member(a, 35, G, "0.0.0.0", -1)); go(socket(AF_INET, SOCK_DGRAM, 0), G, port(a), "l"); heard("it", a); x.sin6_port = htons(port(a)); inet_pton(AF_INET6, "::ffff:224.2.2.3", &x.sin6_addr); say("send to it", sendto(a, "m", 1, 0, (void *)&x, sizeof x)); heard("it", a); return 0; }
int main(int n, char **v) {
  if (n > 1) return six();
  lists(); watch();
  int s = udp("0.0.0.0", 0), p = port(s), o = socket(AF_INET, SOCK_DGRAM, 0);
  printf("joining\n");
  say("any device", member(s, 35, G, "0.0.0.0", -1)); say("again", member(s, 35, G, "0.0.0.0", -1)); say("again, by address", member(s, 35, G, ETH, -1)); say("again, on lo", member(s, 35, G, "127.0.0.1", -1)); say("leave", member(s, 36, G, "0.0.0.0", -1)); say("leave lo", member(s, 36, G, "127.0.0.1", -1)); say("leave, none left", member(s, 36, G, "0.0.0.0", -1));
  say("by number", member(s, 35, G, "0.0.0.0", 2)); say("leave by address", member(s, 36, G, ETH, -1)); say("a device that isn't", member(s, 35, G, "0.0.0.0", 77)); say("leave there", member(s, 36, G, "0.0.0.0", 77)); say("an address that isn't", member(s, 35, G, "10.9.9.9", -1)); say("no group", member(s, 35, "10.0.2.15", "0.0.0.0", -1)); say("leave no group", member(s, 36, "10.0.2.15", "0.0.0.0", -1));
  { struct group_req r = {0}; r.gr_interface = 2; struct sockaddr_in g = in4(G, 0); memcpy(&r.gr_group, &g, sizeof g); say("MCAST_JOIN_GROUP", setsockopt(s, 0, MCAST_JOIN_GROUP, &r, sizeof r)); say("again", setsockopt(s, 0, MCAST_JOIN_GROUP, &r, sizeof r)); say("leave the same way", setsockopt(s, 0, MCAST_LEAVE_GROUP, &r, sizeof r)); r.gr_group.ss_family = 7; say("a strange family", setsockopt(s, 0, MCAST_JOIN_GROUP, &r, sizeof r)); }
  { int n = 0, q = udp("0.0.0.0", 0); char a[20]; while (n < 40) { sprintf(a, "239.1.1.%d", n); if (member(q, 35, a, "0.0.0.0", -1)) break; n++; } printf("groups per socket %d, ", n); say("one more", n < 40 ? -1 : 0); close(q); }
  { int t = socket(AF_INET, SOCK_STREAM, 0); say("a TCP socket", member(t, 35, G, "0.0.0.0", -1)); struct sockaddr_in a = in4(G, 80); say("TCP to a group", connect(t, (void *)&a, sizeof a)); close(t); }
  printf("nobody is a member\n"); say("send", go(o, G, p, "1")); heard("s", s); say("send again", go(o, G, p, "1"));
  printf("who hears\n"); int j = udp("0.0.0.0", p), g = udp(G, p), e = udp(ETH, p), h = udp("239.9.9.9", p), k = udp("0.0.0.0", p), l = udp("127.0.0.1", p); on(k, 0, IP_MULTICAST_ALL, 0);
#define ALL heard("not a member", s); heard("member", j); heard("bound to the group", g); heard("bound to eth0's address", e); heard("bound to another group", h); heard("only its own groups", k); heard("bound to loopback", l)
  member(j, 35, G, "0.0.0.0", -1); say("send", go(o, G, p, "2")); ALL;
  on(o, 0, IP_MULTICAST_TTL, 7); say("ttl 7", go(o, G, p, "3")); heard("member", j); on(o, 0, IP_MULTICAST_TTL, 0); say("ttl 0", go(o, G, p, "3")); heard("member", j); on(o, 0, IP_TTL, 9); on(o, 0, IP_MULTICAST_TTL, 1); go(o, G, p, "4"); heard("member", j);
  on(o, 0, IP_MULTICAST_LOOP, 0); say("no loop", go(o, G, p, "5")); heard("member", j); on(o, 0, IP_MULTICAST_LOOP, 1);
  say("another group", go(o, "224.2.2.4", p, "6")); heard("member", j); heard("not a member", s);
  for (int q; recv(s, &q, 4, MSG_DONTWAIT) > 0;); for (int q; recv(g, &q, 4, MSG_DONTWAIT) > 0;);
  printf("by loopback\n"); { struct ip_mreqn m = {0}; m.imr_address.s_addr = inet_addr("127.0.0.1"); say("way out", setsockopt(o, 0, IP_MULTICAST_IF, &m.imr_address, 4)); say("send", go(o, G, p, "7")); heard("member on eth0", j); member(l, 35, G, "127.0.0.1", -1); member(k, 35, G, "0.0.0.0", 1); go(o, G, p, "8"); ALL;
    memset(&m, 0, sizeof m); m.imr_ifindex = 2; say("way out by number", setsockopt(o, 0, IP_MULTICAST_IF, &m, sizeof m)); go(o, G, p, "9"); ALL; m.imr_ifindex = 1; say("lo by number", setsockopt(o, 0, IP_MULTICAST_IF, &m, sizeof m)); go(o, G, p, "0"); heard("only its own groups", k); go(o, G, p, "0"); for (int q; recv(k, &q, 4, MSG_DONTWAIT) > 0 || recv(s, &q, 4, MSG_DONTWAIT) > 0 || recv(j, &q, 4, MSG_DONTWAIT) > 0 || recv(g, &q, 4, MSG_DONTWAIT) > 0;); m.imr_ifindex = 77; say("a device that isn't", setsockopt(o, 0, IP_MULTICAST_IF, &m, sizeof m)); m.imr_ifindex = 0; say("back to any", setsockopt(o, 0, IP_MULTICAST_IF, &m, sizeof m)); struct in_addr x; socklen_t n = 4; getsockopt(o, 0, IP_MULTICAST_IF, &x, &n); printf("it reads %s\n", inet_ntoa(x)); }
  member(l, 36, G, "127.0.0.1", -1); member(k, 36, G, "0.0.0.0", 1);
  printf("connected\n"); { int c = socket(AF_INET, SOCK_DGRAM, 0); struct sockaddr_in a = in4(G, p), me; socklen_t n = sizeof me; say("connect to the group", connect(c, (void *)&a, sizeof a)); getsockname(c, (void *)&me, &n); printf("it is %s\n", inet_ntoa(me.sin_addr)); say("send", send(c, "a", 1, 0)); heard("member", j); go(o, ETH, port(c), "direct"); heard("the connected one", c); say("a member that is connected elsewhere", connect(e, (void *)&me, sizeof me)); close(c); }
  { int c = udp(G, 0); say("from a socket bound to the group", go(c, G, p, "b")); heard("member", j); close(c); c = udp("127.0.0.1", 0); say("from one bound to loopback", go(c, G, p, "c")); heard("member", j); close(c); }
  { int c = socket(AF_INET, SOCK_DGRAM, 0); struct sockaddr_in a = in4(G, p); struct iovec v = {"d", 1}; char b[CMSG_SPACE(12)] = {0}; struct msghdr m = {&a, sizeof a, &v, 1, b, sizeof b}; struct cmsghdr *h = CMSG_FIRSTHDR(&m); h->cmsg_level = 0; h->cmsg_type = IP_PKTINFO; h->cmsg_len = CMSG_LEN(12); struct in_pktinfo i = {1}; memcpy(CMSG_DATA(h), &i, 12); say("sent by lo, asked for with the message", sendmsg(c, &m, 0)); heard("member on eth0", j); close(c); }
  for (int q; recv(s, &q, 4, MSG_DONTWAIT) > 0;); for (int q; recv(g, &q, 4, MSG_DONTWAIT) > 0;);
  printf("put together, and connected in between\n"); for (int way = 0; way < 2; way++) { int c = socket(AF_INET, SOCK_DGRAM, 0), d = udp("0.0.0.0", 0); member(d, 35, G, "0.0.0.0", -1); struct sockaddr_in x = in4(way ? G : ETH, port(d)), y = in4(way ? ETH : G, port(d)); say(way ? "first half, to the group" : "first half, to the address", sendto(c, "one", 3, MSG_MORE, (void *)&x, sizeof x)); say("connect to the other", connect(c, (void *)&y, sizeof y)); say("second half", send(c, "two", 3, 0)); heard("member", d); close(c); close(d); }
  printf("bound to a device\n"); { struct ifreq r = {"lo"}; on(k, 0, IP_MULTICAST_ALL, 1); say("lo", setsockopt(k, 1, SO_BINDTODEVICE, "lo", 2)); say("eth0", setsockopt(s, 1, SO_BINDTODEVICE, "eth0", 4)); go(o, G, p, "e"); heard("on lo", k); heard("on eth0", s); }
  printf("ports that are shared\n"); { int a = socket(AF_INET, SOCK_DGRAM, 0), b = socket(AF_INET, SOCK_DGRAM, 0); on(a, 1, SO_REUSEPORT, 1); on(b, 1, SO_REUSEPORT, 1); struct sockaddr_in x = in4("0.0.0.0", 0); bind(a, (void *)&x, sizeof x); x.sin_port = htons(port(a)); say("both", bind(b, (void *)&x, sizeof x)); member(a, 35, G, "0.0.0.0", -1); go(o, G, port(a), "f"); heard("one", a); heard("other", b); close(a); close(b); }
  printf("another process\n"); fflush(stdout); if (!fork()) { member(e, 35, "224.7.7.7", "0.0.0.0", -1); go(o, "224.7.7.7", p, "g"); heard("not a member, same machine", j); _exit(0); } wait(0);
  say("leave", member(j, 36, G, "0.0.0.0", -1)); go(o, G, p, "h"); heard("was a member", j); member(j, 35, G, "0.0.0.0", -1); go(o, G, p, "i"); heard("again", j); close(j); go(o, G, p, "j"); for (int q; recv(g, &q, 4, MSG_DONTWAIT) > 0;) ; go(o, G, p, "k"); heard("bound to the group, the member is closed", g);
  printf("two networks\n"); fflush(stdout); { int a = udp("0.0.0.0", 0), q = port(a); say("join here, by lo", member(a, 35, G, "0.0.0.0", 1)); if (!fork()) {
    if (unshare(CLONE_NEWNET)) say("unshare", -1); int b = udp("0.0.0.0", q), c = socket(AF_INET, SOCK_DGRAM, 0); say("join, any device, lo is down", member(b, 35, G, "0.0.0.0", -1)); say("send", go(c, G, q, "n"));
    struct ifreq r = {"lo"}; r.ifr_flags = IFF_UP; say("lo up", ioctl(c, SIOCSIFFLAGS, &r)); say("join, any device", member(b, 35, G, "0.0.0.0", -1)); say("send", go(c, G, q, "o")); say("join, by lo", member(b, 35, G, "0.0.0.0", 1)); struct ip_mreqn m = {0}; m.imr_ifindex = 1; setsockopt(c, 0, IP_MULTICAST_IF, &m, sizeof m); say("send by lo", go(c, G, q, "p")); heard("there", b); _exit(0); } wait(0); heard("here", a); }
  return 0;
}
