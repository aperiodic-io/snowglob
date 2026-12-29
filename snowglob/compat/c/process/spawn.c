// vfork shares memory, posix_spawn reports exec errors, exit_group from a thread
#include "t.h"
#include <pthread.h>
#include <spawn.h>
static void *killer(void *a) { _exit(17); }
extern char **environ;
int main(int c, char **v) {
    if (c > 1) { out("spawned %s\n", v[1]); return 4; }
    volatile int x = 1;
    pid_t p = vfork();
    if (!p) { x = 2; _exit(3); }
    reap("vfork", p); R(x);
    char *a[] = {"me", "child", 0};
    posix_spawn_file_actions_t fa; posix_spawn_file_actions_init(&fa);
    posix_spawn_file_actions_addopen(&fa, 1, "out", O_CREAT | O_WRONLY, 0644);
    PT(posix_spawn(&p, "/proc/self/exe", &fa, 0, a, environ)); reap("spawn", p); show("out");
    PT(posix_spawn(&p, "/missing", 0, 0, a, environ));
    p = MUST(fork());
    if (!p) { pthread_t t; pthread_create(&t, 0, killer, 0); pause(); }
    reap("exit from thread", p);
    return 0;
}
