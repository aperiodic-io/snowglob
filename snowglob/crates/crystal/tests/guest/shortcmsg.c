// A control message with too little in it for its number is refused, and nothing else happens (K1 of the first outside review: the
// bytes were read before the length was looked at, and our kernel ended, with every machine of the customer).
#include "t.h"
#include <netinet/in.h>
int main(void) {
    int u = socket(AF_INET, SOCK_DGRAM, 0);
    struct sockaddr_in at = {AF_INET, htons(9001), {htonl(INADDR_LOOPBACK)}};
    bind(u, (void *)&at, sizeof at);
    for (int t = 0; t < 2; t++)
        for (int l = 0; l < 4; l++) {
            char c[24] = {0};
            struct cmsghdr *h = (void *)c;
            h->cmsg_len = 16 + l;
            h->cmsg_level = IPPROTO_IP;
            h->cmsg_type = t ? IP_TTL : IP_TOS;
            struct iovec v = {"ab", 2};
            struct msghdr q = {&at, sizeof at, &v, 1, c, l ? 24 : 16, 0};
            errno = 0;
            long r = sendmsg(u, &q, MSG_DONTWAIT);
            printf("%s with %d bytes = %ld %s\n", t ? "IP_TTL" : "IP_TOS", l, r, r < 0 ? strerrorname_np(errno) : "");
        }
    return 0;
}
