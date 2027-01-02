// Route netlink requests and what comes back, for the programs nl_*.c.
#define _GNU_SOURCE
#include <errno.h>
#include <linux/netlink.h>
#include <linux/rtnetlink.h>
#include <net/if.h>
#include <poll.h>
#include <sched.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/ioctl.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <unistd.h>
static int s;
static char out[300000] __attribute__((aligned(4)));
static unsigned filled;
// One more message of `n` bytes, whose contents after the header are `p`, behind those that wait in `out`.
static void add(unsigned type, unsigned flags, const void *p, unsigned n) {
    struct nlmsghdr *h = (void *)(out + filled);
    memset(h, 0, NLMSG_ALIGN(n));
    *h = (struct nlmsghdr){.nlmsg_len = n, .nlmsg_type = type, .nlmsg_flags = flags, .nlmsg_seq = 7};
    if (p) memcpy(h + 1, p, n - sizeof *h);
    filled += NLMSG_ALIGN(n);
}
static void go(void) {
    long r = send(s, out, filled, 0);
    printf(" sent %ld %d", r, r < 0 ? errno : 0);
    filled = 0;
}
// One datagram: type and flags of each message, and for an error its length, errno and the length it echoes. False when none waits.
static int take(int flags, int borders) {
    static char b[65536] __attribute__((aligned(4)));
    long n = recv(s, b, sizeof b, MSG_DONTWAIT | flags);
    if (n < 0) {
        if (errno != EAGAIN) printf(" recv %d", errno);
        return 0;
    }
    if (borders) printf(" [");
    for (struct nlmsghdr *m = (void *)b; NLMSG_OK(m, n); m = NLMSG_NEXT(m, n)) {
        printf(" %d/%x", m->nlmsg_type, m->nlmsg_flags);
        if (m->nlmsg_type == NLMSG_ERROR) {
            struct nlmsgerr *e = NLMSG_DATA(m);
            printf("(%d: %d of %d)", m->nlmsg_len, e->error, e->msg.nlmsg_len);
        }
    }
    if (borders) printf(" ]");
    return 1;
}
static void all(int borders) {
    while (take(0, borders));
    printf("\n");
}
static void one(unsigned type, unsigned flags, const void *p, unsigned n) {
    printf("type %u flags %x length %u:", type, flags, n);
    add(type, flags, p, n);
    go();
    all(0);
}
// A network of one's own, the same on every host: lo alone, which is down.
static void begin(void) {
    setvbuf(stdout, 0, _IOFBF, 1 << 16);
    if (unshare(CLONE_NEWUSER | CLONE_NEWNET)) {
        printf("no network of its own: %d\n", errno);
        exit(1);
    }
    s = socket(AF_NETLINK, SOCK_RAW | SOCK_CLOEXEC, NETLINK_ROUTE);
}
static void lo_is(void) {
    struct ifreq r = {.ifr_name = "lo"};
    int u = socket(AF_INET, SOCK_DGRAM, 0);
    printf("lo: %d", ioctl(u, SIOCGIFFLAGS, &r));
    printf(" up %d\n", r.ifr_flags & 1);
    close(u);
}
