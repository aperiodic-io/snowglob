// What Linux says to route netlink requests that are too short or ask for what there isn't, and how it echoes them: padded to 4 bytes.
#include "nl.h"
static char p[256];
// The same request in many lengths, up to `most`.
static void lengths(unsigned type, int family, int index, unsigned flags, unsigned most) {
    memset(p, 0, sizeof p);
    p[0] = family;
    p[4] = index;
    printf("family %d index %d\n", family, index);
    unsigned n[] = {17, 18, 19, 20, 21, 23, 24, 27, 28, 31, 32, 33, 35, 36, 37, 40};
    for (int i = 0; i < 16 && n[i] <= most; i++) one(type, NLM_F_REQUEST | flags, p, n[i]);
}
static void attribute(int at, int type, const char *v, int n) {
    struct rtattr *a = (void *)(p + at);
    a->rta_type = type;
    a->rta_len = RTA_LENGTH(n);
    memcpy(RTA_DATA(a), v, n);
}
int main(void) {
    begin();
    // Links: a header of 16 bytes, for every kind of request.
    unsigned flags[] = {0, NLM_F_ACK, NLM_F_REPLACE, NLM_F_EXCL, NLM_F_REPLACE | NLM_F_EXCL};
    for (int f = 0; f < 5; f++) {
        for (int index = 0; index < 4; index += 3) {
            lengths(RTM_NEWLINK, 0, index, flags[f], 40);
            lengths(RTM_DELLINK, 0, index, flags[f], 31);
            lengths(RTM_SETLINK, 0, index, flags[f], 31);
        }
        // A link that is there: EXCL says so, and REPLACE is not for links.
        lengths(RTM_NEWLINK, 0, 1, flags[f], 40);
    }
    lengths(RTM_GETLINK, 0, 0, 0, 40);
    lengths(RTM_GETLINK, 0, 3, 0, 40);
    lengths(RTM_GETLINK, 0, 1, 0, 40);
    lengths(RTM_GETLINK, 0, -1, 0, 40);
    // By name, and by another name; the index counts first.
    const char *names[] = {"lo", "nothing"};
    for (int i = 0; i < 2; i++)
        for (int type = IFLA_IFNAME; type <= 53; type += 53 - IFLA_IFNAME)
            for (int index = 0; index < 4; index += 3) {
                memset(p, 0, sizeof p);
                p[4] = index;
                attribute(16, type, names[i], strlen(names[i]) + 1);
                printf("%s as %d, index %d: ", names[i], type, index);
                one(RTM_GETLINK, NLM_F_REQUEST, p, 32 + RTA_LENGTH(strlen(names[i]) + 1));
            }
    // IPv4 addresses, a header of 8 bytes.
    for (int f = 0; f < 5; f++) {
        lengths(RTM_NEWADDR, AF_INET, 0, flags[f], 40);
        lengths(RTM_NEWADDR, AF_INET, 1, flags[f], 40);
        lengths(RTM_NEWADDR, AF_UNSPEC, 0, flags[f], 40);
    }
    lengths(RTM_DELADDR, AF_INET, 0, 0, 40);
    lengths(RTM_DELADDR, AF_INET, 1, 0, 40);
    for (int index = 1; index < 4; index += 2)
        for (int bits = 8; bits < 34; bits += 25) {
            memset(p, 0, sizeof p);
            p[0] = AF_INET, p[1] = bits, p[4] = index;
            attribute(8, IFA_LOCAL, "\x7f\0\0\1", 4);
            printf("127.0.0.1/%d on %d: ", bits, index);
            one(RTM_NEWADDR, NLM_F_REQUEST | NLM_F_ACK, p, 32);
        }
    // Routes and rules, 12 bytes; neighbours, 12 bytes; queueing, 20 bytes.
    for (int type = RTM_NEWROUTE; type <= RTM_GETROUTE; type++) lengths(type, AF_INET, 0, 0, 27);
    for (int type = RTM_NEWNEIGH; type <= RTM_GETNEIGH; type++) lengths(type, AF_UNSPEC, 0, 0, 27);
    for (int type = RTM_NEWRULE; type <= RTM_DELRULE; type++) lengths(type, AF_INET, 0, 0, 27);
    for (int type = RTM_NEWQDISC; type <= RTM_GETTFILTER; type++)
        if (type % 4 != 3) lengths(type, AF_UNSPEC, 0, 0, 35);
    return 0;
}
