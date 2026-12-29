// setreuid, setgroups and setegid once the process has dropped root
#include "t.h"
#include <grp.h>
static void ids(void) { uid_t r, e, s; getresuid(&r, &e, &s); out("uid %d %d %d\n", r, e, s); }
int main(void) {
    pid_t p = MUST(fork());
    if (!p) { R(setresuid(1000, 1001, 1002)); R(setreuid(-1, 5)); R(setreuid(1001, 1000)); ids(); R(setreuid(-1, 1001)); ids(); _exit(0); }
    reap("child", p);
    p = MUST(fork());
    if (!p) { R(setresgid(100, 101, 102)); R(setresuid(1000, 1000, 1000)); R(setgroups(0, 0)); R(setegid(102)); R(getegid()); R(setegid(0)); _exit(0); }
    reap("child", p);
    return 0;
}
