// What a datagram says of where it came from and by which device, in a network of one's own: to a group, and to 10.0.2.15,
// which is the address of another device in the first network. Changes the network it runs in, and stops unless it got one of
// its own. Run it natively only under `unshare -n`.
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <net/if.h>
#include <sched.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/socket.h>
#include <unistd.h>
static int s;
static int req(unsigned long cmd, const char *n, const char *a, int fl) {
    struct ifreq r;
    memset(&r, 0, sizeof r);
    strcpy(r.ifr_name, n);
    if (a) {
        struct sockaddr_in *i = (void *)&r.ifr_addr;
        i->sin_family = AF_INET;
        inet_pton(AF_INET, a, &i->sin_addr);
    } else {
        r.ifr_flags = fl;
    }
    return ioctl(s, cmd, &r) ? errno : 0;
}
static void add(const char *n, const char *a) { printf("%s %s: %d\n", n, a, req(SIOCSIFADDR, n, a, 0)); }
// The source of what `g` got, and the device; `spec` also the address of this machine that it came to.
static void hear(int g, int spec) {
    char b[8], c[256];
    struct sockaddr_in f = {0};
    struct iovec v = {b, sizeof b};
    struct msghdr m = {&f, sizeof f, &v, 1, c, sizeof c, 0};
    int n = recvmsg(g, &m, MSG_DONTWAIT);
    printf("  heard %d from %s", n, inet_ntoa(f.sin_addr));
    for (struct cmsghdr *h = n < 0 ? 0 : CMSG_FIRSTHDR(&m); h; h = CMSG_NXTHDR(&m, h))
        if (h->cmsg_type == IP_PKTINFO) {
            struct in_pktinfo *p = (void *)CMSG_DATA(h);
            printf(" if %d", p->ipi_ifindex);
            if (spec) printf(" spec %s", inet_ntoa(p->ipi_spec_dst));
        }
    puts("");
}
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    if (unshare(CLONE_NEWNET) && unshare(CLONE_NEWUSER | CLONE_NEWNET)) return puts("no network of its own"), 1;
    s = socket(AF_INET, SOCK_DGRAM, 0);
    printf("up %d\n", req(SIOCSIFFLAGS, "lo", 0, IFF_UP));
    int g = socket(AF_INET, SOCK_DGRAM, 0), u = socket(AF_INET, SOCK_DGRAM, 0), on = 1;
    setsockopt(g, IPPROTO_IP, IP_PKTINFO, &on, sizeof on);
    struct sockaddr_in a = {.sin_family = AF_INET, .sin_port = htons(4000)};
    bind(g, (void *)&a, sizeof a);
    struct ip_mreqn m = {.imr_ifindex = 1};
    inet_pton(AF_INET, "239.1.1.1", &m.imr_multiaddr);
    printf("join %d\n", setsockopt(g, IPPROTO_IP, IP_ADD_MEMBERSHIP, &m, sizeof m) ? errno : 0);
    struct sockaddr_in t = a;
    t.sin_addr = m.imr_multiaddr;
    m.imr_multiaddr.s_addr = 0;
    printf("by lo %d\n", setsockopt(u, IPPROTO_IP, IP_MULTICAST_IF, &m, sizeof m) ? errno : 0);
    add("lo:0", "127.0.0.2");
    sendto(u, "x", 1, 0, (void *)&t, sizeof t), hear(g, 0);
    add("lo:1", "8.7.6.5");
    add("lo:2", "10.0.2.15");
    add("lo:3", "9.9.9.9");
    sendto(u, "x", 1, 0, (void *)&t, sizeof t), hear(g, 0);
    inet_pton(AF_INET, "10.0.2.15", &t.sin_addr);
    printf("to 10.0.2.15: %d\n", sendto(u, "x", 1, 0, (void *)&t, sizeof t) < 0 ? errno : 0);
    hear(g, 1);
    return 0;
}
