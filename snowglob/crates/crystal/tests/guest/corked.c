// A datagram is put together for an address that this machine has in a network of its own, and sent when the address is gone.
// Such a network has no way out, so it must not go anywhere. With an argument it is put together with MSG_MORE, else with UDP_CORK.
// Changes the network it runs in, and stops unless it got one of its own. Run it natively only under `unshare -n`.
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <net/if.h>
#include <netinet/udp.h>
#include <sched.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/socket.h>
#include <unistd.h>
static int s;
static int set(unsigned long cmd, const char *n, const char *a, int fl) {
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
int main(int argc, char **argv) {
    setvbuf(stdout, 0, _IONBF, 0);
    if (unshare(CLONE_NEWNET) && unshare(CLONE_NEWUSER | CLONE_NEWNET)) return 1;
    s = socket(AF_INET, SOCK_DGRAM, 0);
    int u = socket(AF_INET, SOCK_DGRAM, 0), on = 1, off = 0;
    struct sockaddr_in a = {.sin_family = AF_INET, .sin_port = htons(53)};
    inet_pton(AF_INET, "10.0.2.3", &a.sin_addr);
    printf("up %d\n", set(SIOCSIFFLAGS, "lo", 0, IFF_UP));
    printf("add %d\n", set(SIOCSIFADDR, "lo:0", "10.0.2.3", 0));
    int more = argc > 1; // MSG_MORE and a last send, or UDP_CORK and its end
    if (!more) printf("cork %d\n", setsockopt(u, IPPROTO_UDP, UDP_CORK, &on, 4) ? errno : 0);
    printf("send %d\n", sendto(u, "secret", 6, more ? MSG_MORE : 0, (void *)&a, sizeof a) < 0 ? errno : 0);
    printf("move %d\n", set(SIOCSIFADDR, "lo:0", "9.9.9.9", 0));
    if (more) printf("last %d\n", sendto(u, "!", 1, 0, (void *)&a, sizeof a) < 0 ? errno : 0);
    else printf("uncork %d\n", setsockopt(u, IPPROTO_UDP, UDP_CORK, &off, 4) ? errno : 0);
    return 0;
}
