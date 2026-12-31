// What the addresses of lo are, and do, in a network of one's own: SIOCSIFADDR with a device and with labels, as Linux has it.
// Changes the network it runs in: it stops unless it got one of its own. Run it natively only as `unshare -n ./ifaddrs`.
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <linux/netlink.h>
#include <linux/rtnetlink.h>
#include <net/if.h>
#include <sched.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/socket.h>
#include <unistd.h>
static int s;
static int raw(unsigned long cmd, const char *n, const char *a, int fam, int fl) {
    struct ifreq r;
    memset(&r, 0, sizeof r);
    strncpy(r.ifr_name, n, IFNAMSIZ);
    if (a) {
        struct sockaddr_in *i = (void *)&r.ifr_addr;
        i->sin_family = fam;
        inet_pton(AF_INET, a, &i->sin_addr);
    } else {
        r.ifr_flags = fl;
    }
    return ioctl(s, cmd, &r) ? errno : 0;
}
static int set(const char *n, const char *a) { return raw(SIOCSIFADDR, n, a, AF_INET, 0); }
static void get(const char *n) {
    unsigned long c[] = {SIOCGIFADDR, SIOCGIFNETMASK, SIOCGIFBRDADDR};
    printf("  %s:", n);
    for (int i = 0; i < 3; i++) {
        struct ifreq r;
        memset(&r, 0, sizeof r);
        strncpy(r.ifr_name, n, IFNAMSIZ);
        int e = ioctl(s, c[i], &r) ? errno : 0;
        char b[32] = "-";
        if (!e) inet_ntop(AF_INET, &((struct sockaddr_in *)&r.ifr_addr)->sin_addr, b, sizeof b);
        printf(" %d/%s", e, b);
    }
    struct ifreq r;
    memset(&r, 0, sizeof r);
    strncpy(r.ifr_name, n, IFNAMSIZ);
    int e = ioctl(s, SIOCGIFFLAGS, &r) ? errno : 0;
    printf(" up=%d/%d\n", e, r.ifr_flags & 1);
}
// The IPv4 addresses, by netlink and by SIOCGIFCONF.
static void dump(void) {
    int n = socket(AF_NETLINK, SOCK_RAW, 0);
    struct {
        struct nlmsghdr h;
        struct ifaddrmsg m;
    } q = {{sizeof q, RTM_GETADDR, NLM_F_REQUEST | NLM_F_DUMP, 1, 0}, {.ifa_family = AF_INET}};
    send(n, &q, sizeof q, 0);
    static char b[65536] __attribute__((aligned(8)));
    for (int done = 0; !done;) {
        int l = recv(n, b, sizeof b, 0);
        if (l <= 0) break;
        for (struct nlmsghdr *h = (void *)b; NLMSG_OK(h, l); h = NLMSG_NEXT(h, l)) {
            if (h->nlmsg_type != RTM_NEWADDR) {
                done = 1;
                break;
            }
            struct ifaddrmsg *m = NLMSG_DATA(h);
            printf("  dump /%d scope %d flags %x", m->ifa_prefixlen, m->ifa_scope, m->ifa_flags);
            int al = IFA_PAYLOAD(h);
            for (struct rtattr *r = IFA_RTA(m); RTA_OK(r, al); r = RTA_NEXT(r, al)) {
                char t[32];
                if (r->rta_type == IFA_LOCAL) printf(" %s", inet_ntop(AF_INET, RTA_DATA(r), t, sizeof t));
                if (r->rta_type == IFA_LABEL) printf(" %s", (char *)RTA_DATA(r));
            }
            puts("");
        }
    }
    close(n);
    struct ifreq r[80];
    struct ifconf c = {.ifc_len = sizeof r, .ifc_req = r};
    int e = ioctl(s, SIOCGIFCONF, &c) ? errno : 0;
    printf("  conf %d:", e);
    for (int i = 0; i < c.ifc_len / (int)sizeof *r; i++)
        printf(" %s=%s", r[i].ifr_name, inet_ntoa(((struct sockaddr_in *)&r[i].ifr_addr)->sin_addr));
    puts("");
}
static struct sockaddr_in at(const char *a, int port) {
    struct sockaddr_in x = {.sin_family = AF_INET, .sin_port = htons(port)};
    inet_pton(AF_INET, a, &x.sin_addr);
    return x;
}
static void bnd(const char *a) {
    int t = socket(AF_INET, SOCK_DGRAM, 0);
    struct sockaddr_in x = at(a, 0);
    printf("  bind %s %d\n", a, bind(t, (void *)&x, sizeof x) ? errno : 0);
    close(t);
}
// Where a connection to `a` comes from.
static void from(const char *a) {
    int k = socket(AF_INET, SOCK_DGRAM, 0);
    struct sockaddr_in x = at(a, 9), f = {0};
    socklen_t fl = sizeof f;
    int e = connect(k, (void *)&x, sizeof x) ? errno : 0;
    getsockname(k, (void *)&f, &fl);
    printf("  to %s: %d from %s\n", a, e, inet_ntoa(f.sin_addr));
    close(k);
}
// A request to `a` and its answer, by UDP; a connection by TCP.
static void talk(const char *a, int port) {
    int u = socket(AF_INET, SOCK_DGRAM, 0), c = socket(AF_INET, SOCK_DGRAM, 0);
    struct sockaddr_in x = at(a, port), f = {0};
    socklen_t fl = sizeof f;
    char b[8];
    printf("  udp %s: bind %d", a, bind(u, (void *)&x, sizeof x) ? errno : 0);
    printf(" send %d", sendto(c, "q", 1, 0, (void *)&x, sizeof x) < 0 ? errno : 0);
    printf(" recv %d", (int)recvfrom(u, b, 8, MSG_DONTWAIT, (void *)&f, &fl));
    printf(" from %s", inet_ntoa(f.sin_addr));
    printf(" answer %d", sendto(u, "r", 1, 0, (void *)&f, fl) < 0 ? errno : 0);
    printf(" got %d\n", (int)recv(c, b, 8, MSG_DONTWAIT));
    int l = socket(AF_INET, SOCK_STREAM, 0), k = socket(AF_INET, SOCK_STREAM, 0);
    bind(l, (void *)&x, sizeof x);
    listen(l, 1);
    printf("  tcp %s: connect %d", a, connect(k, (void *)&x, sizeof x) ? errno : 0);
    fl = sizeof f;
    getsockname(k, (void *)&f, &fl);
    printf(" from %s\n", inet_ntoa(f.sin_addr));
    close(u), close(c), close(l), close(k);
}
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    if (unshare(CLONE_NEWNET) && unshare(CLONE_NEWUSER | CLONE_NEWNET)) {
        printf("no network of its own: %d\n", errno);
        return 1;
    }
    // Some systems have new networks move a second address up when the first one goes; the kernel by itself takes it along.
    const char *promote[] = {"/proc/sys/net/ipv4/conf/all/promote_secondaries", "/proc/sys/net/ipv4/conf/lo/promote_secondaries"};
    for (int i = 0; i < 2; i++) {
        int f = open(promote[i], O_WRONLY);
        if (f >= 0) write(f, "0", 1), close(f);
    }
    s = socket(AF_INET, SOCK_DGRAM, 0);
    puts("lo down, as new");
    get("lo"), dump(), bnd("127.0.0.1");
    printf("up %d\n", raw(SIOCSIFFLAGS, "lo", 0, 0, IFF_UP));
    get("lo"), dump();
    puts("a label that is not there");
    get("lo:7");
    printf("  down %d, up %d\n", raw(SIOCSIFFLAGS, "lo:7", 0, 0, 0), raw(SIOCSIFFLAGS, "lo:7", 0, 0, IFF_UP));
    printf("wrong family %d\n", raw(SIOCSIFADDR, "lo:1", "8.7.6.5", AF_INET6, 0));
    printf("multicast %d\n", set("lo:1", "224.0.0.5"));
    printf("no device %d\n", set("nothere:0", "8.7.6.4"));
    printf("add 192.168.7.7 %d\n", set("lo:0", "192.168.7.7"));
    get("lo:0");
    printf("same again as lo:2 %d, as lo:0 %d\n", set("lo:2", "192.168.7.7"), set("lo:0", "192.168.7.7"));
    printf("a second one of its net %d\n", set("lo:3", "192.168.7.8"));
    printf("class A %d, class B %d\n", set("lo:4", "10.1.1.1"), set("lo:5", "172.16.1.1"));
    printf("more of loopback %d\n", set("lo:6", "127.0.0.2"));
    printf("a long name %d\n", set("lo:abcdefghijklmnop", "11.1.1.1"));
    get("lo:3"), get("lo:4"), get("lo:5"), get("lo:6"), get("lo:abcdefghijkl");
    dump();
    puts("where one reaches them from");
    from("192.168.7.7"), from("192.168.7.8"), from("192.168.7.200"), from("10.200.0.1"), from("127.0.0.2"), from("127.3.3.3");
    bnd("192.168.7.200"), bnd("10.9.9.9");
    talk("192.168.7.7", 4567), talk("10.1.1.1", 4568), talk("192.168.7.8", 4569);
    printf("lo:0 to 0.0.0.0 %d\n", set("lo:0", "0.0.0.0"));
    get("lo:0"), get("lo:3"), dump(), bnd("192.168.7.7"), bnd("192.168.7.8");
    printf("add again %d\n", set("lo:0", "192.168.7.7"));
    printf("lo:0 moved %d\n", set("lo:0", "9.9.9.9"));
    get("lo:0"), bnd("192.168.7.7"), bnd("9.9.9.9");
    printf("lo:0 down %d\n", raw(SIOCSIFFLAGS, "lo:0", 0, 0, 0));
    get("lo"), get("lo:0"), bnd("9.9.9.9");
    printf("lo to 5.6.7.8 %d\n", set("lo", "5.6.7.8"));
    get("lo"), dump(), bnd("127.0.0.1"), bnd("5.6.7.8"), from("5.6.7.8"), from("5.0.0.1");
    printf("lo down %d\n", raw(SIOCSIFFLAGS, "lo", 0, 0, 0));
    get("lo"), dump(), bnd("127.0.0.1"), bnd("5.6.7.8");
    printf("lo up %d\n", raw(SIOCSIFFLAGS, "lo", 0, 0, IFF_UP));
    get("lo"), dump(), bnd("127.0.0.1"), bnd("5.6.7.8");
    // Loopback is this machine's before any address was given, and from then on only as far as an address says so.
    static const char *how[] = {"nothing given", "given and taken while down", "up and all taken"};
    for (int i = 0; i < 3; i++) {
        if (unshare(CLONE_NEWNET)) return printf("no new network: %d\n", errno), 1;
        close(s);
        s = socket(AF_INET, SOCK_DGRAM, 0);
        puts(how[i]);
        if (i == 0) printf("  taken %d\n", set("lo", "0.0.0.0"));
        if (i == 1) printf("  given %d\n", set("lo", "8.7.6.5")), bnd("127.0.0.1"), printf("  taken %d\n", set("lo", "0.0.0.0"));
        if (i == 2) printf("  up %d taken %d\n", raw(SIOCSIFFLAGS, "lo", 0, 0, IFF_UP), set("lo", "0.0.0.0"));
        dump(), bnd("127.0.0.1"), bnd("127.3.3.3"), from("127.0.0.1");
    }
    return 0;
}
