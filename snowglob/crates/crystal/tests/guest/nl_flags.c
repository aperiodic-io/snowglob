// A request to change a link that names no flag and no change leaves lo as it is: up stays up. Flags without a change are all of them.
#include "nl.h"
int main(void) {
    begin();
    unsigned v[][2] = {{0, 0}, {IFF_UP, 0}, {0, 0}, {0, IFF_UP}, {IFF_UP, IFF_UP}, {0, 0}, {0, ~0u}, {0, 0}};
    for (int i = 0; i < 8; i++) {
        struct ifinfomsg m = {.ifi_index = 1, .ifi_flags = v[i][0], .ifi_change = v[i][1]};
        one(RTM_NEWLINK, NLM_F_REQUEST | NLM_F_ACK, &m, 32);
        printf("flags %x change %x ", v[i][0], v[i][1]);
        lo_is();
    }
    return 0;
}
