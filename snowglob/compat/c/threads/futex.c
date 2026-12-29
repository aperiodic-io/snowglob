// raw futex: value mismatch, timeout, wake counts, requeue, bitset, across processes in shared memory
#include "t.h"
#include <linux/futex.h>
#include <pthread.h>
static int fx(int *u, int op, int v, void *t, int *u2, int v3) { return syscall(SYS_futex, u, op, v, t, u2, v3); }
static int w1, w2; static volatile int woke;
static void *waiter(void *a) { while (fx(&w1, FUTEX_WAIT_PRIVATE, 0, 0, 0, 0) < 0 && errno == EINTR) {} __sync_fetch_and_add(&woke, 1); return 0; }
static void settle(int n) { for (int i = 0; i < 3000 && woke < n; i++) ms(1); }
int main(void) {
    int x = 5; struct timespec t = {0, 20000000}; R(fx(&x, FUTEX_WAIT, 4, 0, 0, 0)); long long s = now_ms(); R(fx(&x, FUTEX_WAIT, 5, &t, 0, 0)); OK(now_ms() - s >= 19); R(fx(&x, FUTEX_WAKE, 10, 0, 0, 0));
    R(fx((int *)((char *)&x + 1), FUTEX_WAIT, 5, &t, 0, 0)); R(fx((int *)16, FUTEX_WAIT, 5, &t, 0, 0)); R(fx(&x, 99, 0, 0, 0, 0)); t.tv_nsec = 2000000000; R(fx(&x, FUTEX_WAIT, 5, &t, 0, 0));
    struct timespec abs; clock_gettime(CLOCK_MONOTONIC, &abs); R(fx(&x, FUTEX_WAIT_BITSET, 5, &abs, 0, -1)); R(fx(&x, FUTEX_WAIT_BITSET, 5, &abs, 0, 0));
    pthread_t th[4]; for (int i = 0; i < 4; i++) pthread_create(&th[i], 0, waiter, 0);
    ms(100); R(fx(&w1, FUTEX_WAKE_PRIVATE, 1, 0, 0, 0)); settle(1); R(woke); R(fx(&w1, FUTEX_CMP_REQUEUE_PRIVATE, 1, (void *)1L, &w2, 7)); R(fx(&w1, FUTEX_CMP_REQUEUE_PRIVATE, 1, (void *)1L, &w2, 0)); settle(2); R(woke);
    R(fx(&w2, FUTEX_WAKE_PRIVATE, 99, 0, 0, 0)); settle(3); R(woke); R(fx(&w1, FUTEX_WAKE_PRIVATE, 99, 0, 0, 0)); for (int i = 0; i < 4; i++) pthread_join(th[i], 0); R(woke);
    int *m = mmap(0, 4096, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS, -1, 0); pid_t p = MUST(fork()); if (!p) { while (!__atomic_load_n(m, __ATOMIC_ACQUIRE)) fx(m, FUTEX_WAIT, 0, 0, 0, 0); _exit(m[1]); } ms(30); m[1] = 21; __atomic_store_n(m, 1, __ATOMIC_RELEASE); fx(m, FUTEX_WAKE, 1, 0, 0, 0); reap("waiter process", p);
    return 0;
}
