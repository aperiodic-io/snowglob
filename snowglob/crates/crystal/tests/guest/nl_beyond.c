// Types 124 to 127, above the last one that route netlink has: refused whatever they carry, a header alone too, and whoever asks.
#include "nl.h"
static void ask(void) {
    unsigned flags[] = {0, NLM_F_ACK, NLM_F_DUMP, NLM_F_DUMP | NLM_F_ACK};
    for (int t = 120; t < 130; t++)
        for (int f = 0; f < 4; f++) {
            one(t, NLM_F_REQUEST | flags[f], 0, 16);
            if (t >= 124) one(t, NLM_F_REQUEST | flags[f], 0, 20);
        }
}
int main(void) {
    fflush(stdout);
    if (!fork()) {
        // Without any right.
        printf("setuid: %d\n", setuid(65534));
        s = socket(AF_NETLINK, SOCK_RAW | SOCK_CLOEXEC, NETLINK_ROUTE);
        ask();
        fflush(stdout);
        _exit(0);
    }
    wait(0);
    begin();
    ask();
    return 0;
}
