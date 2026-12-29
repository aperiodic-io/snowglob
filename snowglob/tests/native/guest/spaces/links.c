// What a program sees of the network devices in a new network namespace, before and after loopback comes up: by netlink and by ioctl.
// Same lines on Linux and here. As root: links
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <ifaddrs.h>
#include <linux/netlink.h>
#include <linux/rtnetlink.h>
#include <net/if.h>
#include <sched.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/socket.h>
#include <unistd.h>
static void ask(const char *what, int type, int flags, int index, const char *name) {
  int s = socket(AF_NETLINK, SOCK_RAW, 0);
  struct { struct nlmsghdr h; struct ifinfomsg i; char room[64]; } q = {{NLMSG_LENGTH(sizeof(struct ifinfomsg)), type, NLM_F_REQUEST | flags, 7, 0}, {AF_UNSPEC}};
  q.i.ifi_index = index;
  if (name) { struct rtattr *a = (void *)((char *)&q + NLMSG_ALIGN(q.h.nlmsg_len)); a->rta_type = IFLA_IFNAME; a->rta_len = RTA_LENGTH(strlen(name) + 1); strcpy(RTA_DATA(a), name); q.h.nlmsg_len = NLMSG_ALIGN(q.h.nlmsg_len) + RTA_ALIGN(a->rta_len); }
  send(s, &q, q.h.nlmsg_len, 0);
  printf("%s:", what);
  for (int more = 1; more;) {
    static char b[65536]; int n = recv(s, b, sizeof b, 0); more = (flags & NLM_F_DUMP) != 0;
    if (n <= 0) { printf(" nothing, %s", strerror(errno)); break; }
    for (struct nlmsghdr *h = (void *)b; NLMSG_OK(h, n); h = NLMSG_NEXT(h, n)) {
      if (h->nlmsg_type == NLMSG_DONE) { printf(" done"); more = 0; break; }
      if (h->nlmsg_type == NLMSG_ERROR) { printf(" error %d", ((struct nlmsgerr *)NLMSG_DATA(h))->error); more = 0; break; }
      if (h->nlmsg_type == RTM_NEWLINK) { struct ifinfomsg *i = NLMSG_DATA(h); int len = IFLA_PAYLOAD(h); printf(" link %d type %d flags %x", i->ifi_index, i->ifi_type, i->ifi_flags);
        for (struct rtattr *a = IFLA_RTA(i); RTA_OK(a, len); a = RTA_NEXT(a, len)) { if (a->rta_type == IFLA_IFNAME) printf(" %s", (char *)RTA_DATA(a)); if (a->rta_type == IFLA_OPERSTATE) printf(" state %d", *(unsigned char *)RTA_DATA(a)); if (a->rta_type == IFLA_MTU) printf(" mtu %d", *(int *)RTA_DATA(a)); if (a->rta_type == IFLA_QDISC) printf(" %s", (char *)RTA_DATA(a)); }
      } else if (h->nlmsg_type == RTM_NEWADDR) { struct ifaddrmsg *i = NLMSG_DATA(h); if (i->ifa_family == AF_INET) printf(" addr of %d /%d scope %d", i->ifa_index, i->ifa_prefixlen, i->ifa_scope); }
    }
  }
  puts(""); close(s);
}
static void ctl(const char *what, unsigned long c, const char *name) { int s = socket(AF_INET, SOCK_DGRAM, 0); struct ifreq r = {0}; strcpy(r.ifr_name, name); int e = ioctl(s, c, &r); printf("%s of %s: %s", what, name, e ? strerror(errno) : "ok"); if (!e) printf(" %x", c == SIOCGIFADDR ? ((struct sockaddr_in *)&r.ifr_addr)->sin_addr.s_addr : c == SIOCGIFFLAGS ? (unsigned short)r.ifr_flags : r.ifr_ifindex); puts(""); close(s); }
static void look(void) {
  ask("links", RTM_GETLINK, NLM_F_DUMP, 0, 0); ask("link 1", RTM_GETLINK, 0, 1, 0); ask("link 2", RTM_GETLINK, 0, 2, 0); ask("lo", RTM_GETLINK, 0, 0, "lo"); ask("eth0", RTM_GETLINK, 0, 0, "eth0"); ask("addresses", RTM_GETADDR, NLM_F_DUMP, 0, 0);
  for (int i = 0; i < 2; i++) { const char *n = i ? "eth0" : "lo"; ctl("number", SIOCGIFINDEX, n); ctl("flags", SIOCGIFFLAGS, n); ctl("address", SIOCGIFADDR, n); }
  struct ifconf c = {0}; int s = socket(AF_INET, SOCK_DGRAM, 0); ioctl(s, SIOCGIFCONF, &c); printf("SIOCGIFCONF: %d bytes\n", c.ifc_len); close(s);
  struct ifaddrs *a = 0; int n = 0; if (!getifaddrs(&a)) for (struct ifaddrs *i = a; i; i = i->ifa_next) if (i->ifa_addr && i->ifa_addr->sa_family != AF_INET6) n++; printf("getifaddrs: %d\n", n);
}
int main() {
  if (unshare(CLONE_NEWUSER | CLONE_NEWNET)) return perror("unshare"), 1;
  look(); puts("-- up");
  int s = socket(AF_NETLINK, SOCK_RAW, 0); struct { struct nlmsghdr h; struct ifinfomsg i; } q = {{sizeof q, RTM_NEWLINK, NLM_F_REQUEST | NLM_F_ACK, 1, 0}, {AF_UNSPEC, 0, 0, 1, IFF_UP, IFF_UP}}; send(s, &q, sizeof q, 0);
  struct { struct nlmsghdr h; struct nlmsgerr e; } r; recv(s, &r, sizeof r, 0); printf("%d %x\n", r.e.error, r.h.nlmsg_flags); look();
}
