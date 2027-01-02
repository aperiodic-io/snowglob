// Long sends of messages that nobody answers, many in one call, by a network with many addresses. `t KIND`: 0 messages about
// messages, 1 no requests, 2 lo up and down, 3 requests of a header alone.
#include "nl.h"
int main(int argc, char **argv) {
    begin();
    int u = socket(AF_INET, SOCK_DGRAM, 0), given = 0;
    for (int i = 0; i < 62; i++) {
        struct ifreq r = {0};
        snprintf(r.ifr_name, IFNAMSIZ, "lo:%d", i);
        unsigned char a[] = {AF_INET, 0, 0, 0, 192, 168, i, 1};
        memcpy(&r.ifr_addr, a, sizeof a);
        given += !ioctl(u, SIOCSIFADDR, &r);
    }
    int kind = atoi(argv[1]);
    struct ifinfomsg m = {.ifi_index = 1, .ifi_change = IFF_UP};
    unsigned types[] = {NLMSG_NOOP, RTM_NEWLINK, RTM_NEWLINK, RTM_GETROUTE};
    for (int i = 0; filled + 32 <= 212960; i++) {
        m.ifi_flags = i % 2 ? IFF_UP : 0;
        add(types[kind], kind == 1 ? 0 : NLM_F_REQUEST, kind == 2 ? &m : 0, kind == 2 ? 32 : 16);
    }
    static struct mmsghdr v[128];
    struct iovec o = {out, filled};
    for (int i = 0; i < 128; i++) v[i].msg_hdr = (struct msghdr){.msg_iov = &o, .msg_iovlen = 1};
    printf("addresses %d sends %d\n", given, sendmmsg(s, v, 128, 0));
    return 0;
}
