// Which datagrams answers come in, and that a socket has one list under way at a time: until its first part is read, whoever asks
// for another gets EBUSY. The end of a list comes behind what else was answered until then.
#include "nl.h"
#define R NLM_F_REQUEST
static struct ifinfomsg lo = {.ifi_index = 1}, none = {.ifi_index = 9};
static void links(unsigned flags) { add(RTM_GETLINK, R | NLM_F_DUMP | flags, 0, 32); }
static void addrs(void) { add(RTM_GETADDR, R | NLM_F_DUMP, 0, 24); }
static void link1(unsigned flags) { add(RTM_GETLINK, R | flags, &lo, 32); }
static void rest(const char *what) {
    printf("%s:", what);
    go();
    all(1);
}
int main(void) {
    begin();
    link1(0), rest("a link");
    link1(NLM_F_ACK), rest("a link and an acknowledgement");
    link1(NLM_F_ACK), link1(NLM_F_ACK), rest("twice");
    add(RTM_GETLINK, R | NLM_F_ACK, &none, 32), rest("no link");
    links(0), rest("a list");
    links(NLM_F_ACK), rest("a list with an acknowledgement");
    links(0), links(0), rest("two lists");
    links(0), links(0), links(NLM_F_ACK), rest("three lists");
    links(0), link1(NLM_F_ACK), rest("a list and a link");
    link1(0), links(0), link1(0), rest("a link, a list and a link");
    links(0), addrs(), rest("links and addresses");
    addrs(), links(0), rest("addresses, which there are none of, and links");
    addrs(), addrs(), rest("no addresses twice");
    links(0), add(200, R | NLM_F_DUMP, 0, 32), rest("a list and what there isn't");
    links(0), add(RTM_GETLINK, R | NLM_F_DUMP, 0, 16), rest("a list and a header alone");
    links(0), add(RTM_GETLINK, NLM_F_DUMP | NLM_F_ACK, 0, 32), rest("a list and no request");
    // In sends of their own.
    printf("unread:"), links(0), go(), links(0), go(), all(1);
    printf("read in part:"), links(0), go(), take(0, 1), links(0), go(), all(1);
    printf("looked at:"), links(0), go(), take(MSG_PEEK, 1), links(0), go(), all(1);
    printf("one read before:"), link1(0), go(), links(0), go(), take(0, 1), links(0), go(), all(1);
    // A buffer that can't be written.
    printf("lost:"), links(0), go(), printf(" %ld", (long)recv(s, (void *)8, 100, MSG_DONTWAIT)), printf(" %d", errno), links(0), go(), all(1);
    // The end is news of its own.
    int e = epoll_create1(0);
    struct epoll_event v = {.events = EPOLLIN | EPOLLET};
    epoll_ctl(e, EPOLL_CTL_ADD, s, &v);
    printf("news:"), links(0), go();
    for (int i = 0; i < 2; i++) printf(" %d", epoll_wait(e, &v, 1, 0));
    for (int i = 0; i < 3; i++) take(0, 1), printf(" %d", epoll_wait(e, &v, 1, 0));
    printf("\n");
    // Another socket has a list of its own.
    int first = s;
    printf("two sockets:"), links(0), go();
    s = socket(AF_NETLINK, SOCK_RAW | SOCK_CLOEXEC, NETLINK_ROUTE);
    links(0), go(), all(1);
    s = first;
    all(1);
    return 0;
}
