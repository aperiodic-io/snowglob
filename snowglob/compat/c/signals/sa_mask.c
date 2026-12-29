// sa_mask holds back other signals until the handler returns
#include "t.h"
static void order(int s) { out("enter %s\n", sname(s)); if (s == SIGUSR1) raise(SIGUSR2); out("leave %s\n", sname(s)); }
int main(void) {
    struct sigaction a;
    a = (struct sigaction){.sa_handler = order}; sigaction(SIGUSR1, &a, 0); sigaction(SIGUSR2, &a, 0); raise(SIGUSR1);
    sigaddset(&a.sa_mask, SIGUSR2); sigaction(SIGUSR1, &a, 0); raise(SIGUSR1);
    return 0;
}
