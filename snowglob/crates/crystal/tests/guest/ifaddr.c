// An address of its own on lo, in a network of its own: `ip addr add 8.7.6.5 dev lo label lo:0`, as the tests of snowglob's
// image fetcher do it (crates/mold/src/http.rs), with the ioctls of ifconfig. A user namespace makes it the caller's to change.
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <net/if.h>
#include <netinet/in.h>
#include <sched.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/socket.h>
#include <unistd.h>
static int s;
static int req(unsigned long cmd, const char *name, const char *addr, short flags) {
    struct ifreq r;
    memset(&r, 0, sizeof r);
    strncpy(r.ifr_name, name, IFNAMSIZ - 1);
    if (addr) {
        struct sockaddr_in *a = (struct sockaddr_in *)&r.ifr_addr;
        a->sin_family = AF_INET;
        inet_pton(AF_INET, addr, &a->sin_addr);
    } else {
        r.ifr_flags = flags;
    }
    return ioctl(s, cmd, &r) ? errno : 0;
}
static void address(const char *name) {
    struct ifreq r;
    memset(&r, 0, sizeof r);
    strncpy(r.ifr_name, name, IFNAMSIZ - 1);
    int e = ioctl(s, SIOCGIFADDR, &r) ? errno : 0;
    char b[32] = "-";
    if (!e) inet_ntop(AF_INET, &((struct sockaddr_in *)&r.ifr_addr)->sin_addr, b, sizeof b);
    printf("address of %s: %d %s\n", name, e, b);
}
int main(void) {
    // Without a network of its own the rest would change the network of whoever runs this.
    int no = unshare(CLONE_NEWUSER | CLONE_NEWNET) ? errno : 0;
    printf("unshare: %d\n", no);
    if (no) return 1;
    s = socket(AF_INET, SOCK_DGRAM, 0);
    printf("lo up: %d\n", req(SIOCSIFFLAGS, "lo", 0, IFF_UP | IFF_LOOPBACK | IFF_RUNNING));
    printf("8.7.6.5 on lo:0: %d\n", req(SIOCSIFADDR, "lo:0", "8.7.6.5", 0));
    address("lo");
    address("lo:0");
    // The address is this machine's own now: one can listen on it and be reached there.
    int l = socket(AF_INET, SOCK_STREAM, 0);
    struct sockaddr_in a = {.sin_family = AF_INET, .sin_port = htons(4567)};
    inet_pton(AF_INET, "8.7.6.5", &a.sin_addr);
    printf("bind: %d\n", bind(l, (void *)&a, sizeof a) ? errno : 0);
    printf("listen: %d\n", listen(l, 1) ? errno : 0);
    int c = socket(AF_INET, SOCK_STREAM, 0);
    printf("connect: %d\n", connect(c, (void *)&a, sizeof a) ? errno : 0);
    // Not one that isn't there.
    printf("on a device that isn't there: %d\n", req(SIOCSIFADDR, "nothere:0", "8.7.6.4", 0));
    return 0;
}
