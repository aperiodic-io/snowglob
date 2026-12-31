// Messages without bytes take our memory too: their number has to end somewhere, in one queue and in all together.
#include "t.h"
#include <mqueue.h>
int main(void) {
    struct mq_attr a = {.mq_maxmsg = 60000, .mq_msgsize = 1};
    // What the user may have ends it first; raising that needs root's right, which the guest has.
    P(mq_open("/z", O_CREAT | O_RDWR, 0600, &a));
    struct rlimit l = {RLIM_INFINITY, RLIM_INFINITY};
    P(setrlimit(RLIMIT_MSGQUEUE, &l));
    long all = 0; int q = 0, e = 0;
    for (; q < 40 && !e; q++) {
        char n[16]; sprintf(n, "/z%d", q);
        mqd_t d = mq_open(n, O_CREAT | O_RDWR | O_NONBLOCK, 0600, &a);
        if (d < 0) { e = errno; break; }
        int i = 0; while (i < 60000 && mq_send(d, "", 0, i / 2) == 0) i++;
        all += i;
        if (i < 60000) e = errno;
    }
    printf("ended with %s after %ld messages\n", e ? strerrorname_np(e) : "nothing", all);
    for (int i = 0; i <= q; i++) { char n[16]; sprintf(n, "/z%d", i); mq_unlink(n); }
    return 0;
}
