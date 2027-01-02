// Messages without NLM_F_REQUEST: Linux does nothing with them, and acknowledges them where that is asked for.
#include "nl.h"
int main(void) {
    begin();
    struct ifinfomsg up = {.ifi_index = 1, .ifi_flags = IFF_UP, .ifi_change = IFF_UP};
    unsigned types[] = {NLMSG_NOOP, RTM_NEWLINK, RTM_DELLINK, RTM_GETLINK, RTM_SETLINK, RTM_NEWADDR, RTM_GETADDR, RTM_GETROUTE, 124, 200};
    unsigned flags[] = {0, NLM_F_ACK, NLM_F_DUMP, NLM_F_DUMP | NLM_F_ACK};
    for (int t = 0; t < 10; t++)
        for (int f = 0; f < 4; f++) {
            one(types[t], flags[f], 0, 16);
            one(types[t], flags[f], &up, 16 + sizeof up);
        }
    lo_is();
    // The next message of the same send is looked at.
    add(RTM_NEWLINK, 0, &up, 16 + sizeof up);
    add(RTM_GETLINK, NLM_F_REQUEST, &up, 16 + sizeof up);
    go();
    all(0);
    one(RTM_NEWLINK, NLM_F_REQUEST | NLM_F_ACK, &up, 16 + sizeof up);
    lo_is();
    return 0;
}
