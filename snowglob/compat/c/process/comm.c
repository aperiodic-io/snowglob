// the command name: set by exec from the file name, cut to 15 bytes, per thread, inherited by fork
#include "t.h"
#include <sys/prctl.h>
static void comm(void) { char n[17] = {0}; prctl(PR_GET_NAME, n); out("%s\n", n); }
int main(int c, char **v) {
    comm();
    if (c > 1) return 0;
    R(prctl(PR_SET_NAME, "0123456789abcdefXYZ")); comm(); show("/proc/self/comm");
    pid_t p = MUST(fork()); if (!p) { comm(); char *a[] = {"argv0 is not used", "x", 0}; execv("/proc/self/exe", a); _exit(1); }
    reap("child", p);
    return 0;
}
