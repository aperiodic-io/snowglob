// How much one send takes: the send buffer less 32 bytes. Every message in it is looked at.
#include "nl.h"
// `n` bytes of requests that nobody answers, and at the end one for an acknowledgement.
static void fill(unsigned n) {
    while (filled + 32 <= n) add(RTM_GETLINK, NLM_F_REQUEST, 0, 16);
    add(RTM_GETLINK, NLM_F_REQUEST | NLM_F_ACK, 0, 16);
    memset(out + filled, 0, n - filled);
    filled = n;
    printf("%u:", n);
    go();
    all(0);
}
int main(void) {
    begin();
    unsigned n[] = {16, 65520, 65536, 65540, 65552, 131072, 200000, 212944, 212960, 212961, 212976, 250000};
    for (int i = 0; i < 12; i++) fill(n[i]);
    int sizes[] = {1, 10000, 50000};
    for (int i = 0; i < 3; i++) {
        int v = sizes[i];
        socklen_t l = sizeof v;
        setsockopt(s, SOL_SOCKET, SO_SNDBUF, &v, sizeof v);
        getsockopt(s, SOL_SOCKET, SO_SNDBUF, &v, &l);
        printf("SO_SNDBUF %d\n", v);
        fill(v - 48), fill(v - 32), fill(v - 31), fill(v);
    }
    // A socket without a number has one after a send that was too long.
    s = socket(AF_NETLINK, SOCK_RAW | SOCK_CLOEXEC, NETLINK_ROUTE);
    fill(250000);
    struct sockaddr_nl a;
    socklen_t l = sizeof a;
    getsockname(s, (void *)&a, &l);
    printf("numbered %d\n", a.nl_pid != 0);
    return 0;
}
