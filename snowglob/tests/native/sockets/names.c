// What C libraries ask of netlink: who sent the answer. They drop one that does not come from the kernel (port 0), and wait for ever. Built with glibc and with musl.
#include <arpa/inet.h>
#include <ifaddrs.h>
#include <linux/netlink.h>
#include <linux/rtnetlink.h>
#include <net/if.h>
#include <netdb.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>
static const char *now = "";
static void sender(const char *how, socklen_t l, struct sockaddr_nl *a, int n) { printf("%s: length %d, family %d, port %d, groups %d, an answer %d\n", how, (int)l, a->nl_family, a->nl_pid, a->nl_groups, n > 0); fflush(stdout); }
#include <signal.h>
static void late(int s) { write(1, now, strlen(now)); write(1, " hangs\n", 7); _exit(1); }
int main(void) {
  signal(SIGALRM, late); alarm(5);
  struct { struct nlmsghdr h; struct rtgenmsg g; } q = {{sizeof q, RTM_GETLINK, NLM_F_REQUEST | NLM_F_DUMP, 7, 0}, {0}};
  static char b[65536];
  for (int k = 0; k < 2; k++) {
    int s = socket(AF_NETLINK, SOCK_RAW, 0); struct sockaddr_nl a; memset(&a, 255, sizeof a); send(s, &q, sizeof q, 0);
    if (k) { socklen_t l = sizeof a; int n = recvfrom(s, b, sizeof b, 0, (void *)&a, &l); sender("recvfrom", l, &a, n); }
    else { struct iovec v = {b, sizeof b}; struct msghdr m = {&a, sizeof a, &v, 1}; int n = recvmsg(s, &m, 0); sender("recvmsg", m.msg_namelen, &a, n); }
    close(s);
  }
  now = "getifaddrs"; struct ifaddrs *i = 0, *p; int r = getifaddrs(&i), lo = 0; for (p = i; p; p = p->ifa_next) lo |= !strcmp(p->ifa_name, "lo"); printf("getifaddrs %d, has lo %d\n", r, lo); fflush(stdout);
  now = "getaddrinfo"; struct addrinfo h = {.ai_flags = AI_ADDRCONFIG | AI_NUMERICHOST, .ai_socktype = SOCK_STREAM}, *o = 0; r = getaddrinfo("127.0.0.1", "80", &h, &o); printf("getaddrinfo %d %s\n", r, r ? "" : inet_ntoa(((struct sockaddr_in *)o->ai_addr)->sin_addr)); fflush(stdout);
  now = "if_nameindex"; struct if_nameindex *x = if_nameindex(); printf("if_nameindex %d\n", x != 0); return 0;
}
