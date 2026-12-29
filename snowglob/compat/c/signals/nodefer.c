// the signal being handled is blocked, unless SA_NODEFER is set
#include "t.h"
static volatile int depth;
static int left;
static void nest(int s) { depth++; if (left-- > 0) { raise(s); out("in handler, depth %d\n", depth); } depth--; }
int main(void) {
    struct sigaction a;
    a = (struct sigaction){.sa_handler = nest}; sigaction(SIGUSR1, &a, 0); left = 2; raise(SIGUSR1); out("deferred done\n");
    a.sa_flags = SA_NODEFER; sigaction(SIGUSR1, &a, 0); left = 2; raise(SIGUSR1);
    return 0;
}
