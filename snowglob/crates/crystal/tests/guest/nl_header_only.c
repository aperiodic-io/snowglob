// Route netlink requests of a header alone, without even the byte of a family, with and without NLM_F_DUMP and NLM_F_ACK:
// what comes back, as Linux answers them. Linux answers none of them but with an acknowledgement where one is asked for.
#include <errno.h>
#include <linux/netlink.h>
#include <linux/rtnetlink.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>
static int s;
// Sends one request of `n` bytes, then says what came back: each message's type, and for an error its errno.
// With `brief`, only whether devices came and the list ended: which devices there are depends on the host.
static void ask_as(int brief, const char *what, unsigned short type, unsigned short flags, unsigned n) {
    char b[64];
    memset(b, 0, sizeof b);
    struct nlmsghdr *h = (struct nlmsghdr *)b;
    h->nlmsg_len = n;
    h->nlmsg_type = type;
    h->nlmsg_flags = NLM_F_REQUEST | flags;
    h->nlmsg_seq = 7;
    struct sockaddr_nl k = {.nl_family = AF_NETLINK};
    long sent = sendto(s, b, n, 0, (struct sockaddr *)&k, sizeof k);
    printf("%s: sent %ld %d;", what, sent, sent < 0 ? errno : 0);
    static char r[65536];
    int links = 0, last = -1;
    for (;;) {
        long got = recv(s, r, sizeof r, MSG_DONTWAIT);
        if (got < 0) break;
        for (struct nlmsghdr *m = (struct nlmsghdr *)r; NLMSG_OK(m, got); m = NLMSG_NEXT(m, got)) {
            links += m->nlmsg_type == RTM_NEWLINK;
            last = m->nlmsg_type;
            if (brief) continue;
            printf(" type %d seq %u", m->nlmsg_type, m->nlmsg_seq);
            if (m->nlmsg_type == NLMSG_ERROR) printf(" error %d", ((struct nlmsgerr *)NLMSG_DATA(m))->error);
        }
    }
    if (brief) printf(" devices %d last %d", links > 0, last);
    printf("\n");
}
static void ask(const char *what, unsigned short type, unsigned short flags, unsigned n) { ask_as(0, what, type, flags, n); }
int main(void) {
    s = socket(AF_NETLINK, SOCK_RAW | SOCK_CLOEXEC, NETLINK_ROUTE);
    printf("socket: %d\n", s < 0 ? errno : 0);
    if (s < 0) return 1;
    unsigned short types[] = {RTM_GETLINK, RTM_GETADDR, RTM_GETROUTE, RTM_GETNEIGH};
    const char *names[] = {"GETLINK", "GETADDR", "GETROUTE", "GETNEIGH"};
    for (int i = 0; i < 4; i++) {
        char what[64];
        snprintf(what, sizeof what, "%s dump", names[i]);
        ask(what, types[i], NLM_F_DUMP, 16);
        snprintf(what, sizeof what, "%s dump ack", names[i]);
        ask(what, types[i], NLM_F_DUMP | NLM_F_ACK, 16);
        snprintf(what, sizeof what, "%s", names[i]);
        ask(what, types[i], 0, 16);
        snprintf(what, sizeof what, "%s ack", names[i]);
        ask(what, types[i], NLM_F_ACK, 16);
    }
    // The socket still answers a whole request afterwards.
    ask_as(1, "GETLINK dump with a family", RTM_GETLINK, NLM_F_DUMP, 32);
    return 0;
}
