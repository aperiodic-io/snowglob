// timeout: 5. The main thread calls pthread_exit, the process lives until the last thread is done
#include "t.h"
#include <pthread.h>
static void *other(void *a) { ms(30); out("other thread still runs\n"); return 0; }
int main(void) {
    pid_t p = MUST(fork()); pthread_t t;
    if (!p) { pthread_create(&t, 0, other, 0); pthread_exit(0); }
    reap("child", p);
    pthread_create(&t, 0, other, 0);
    pthread_exit(0);
}
