// Four threads count the same number into 10,000 pages, round after round, none ahead of the others by more than a round.
#define _GNU_SOURCE
#include <pthread.h>
#include <stdio.h>
#include <sys/mman.h>
#include <unistd.h>
#define AT ((char *)0x10000000000)
#define EACH 2500L
static long here;
static volatile long round_no = 1;
static void *count(void *x) {
    char *mine = AT + (long)x * EACH * 4096;
    for (long n = 1;; n++) {
        for (long i = 0; i < EACH; i++) *(volatile long *)(mine + i * 4096) = n;
        if (__atomic_add_fetch(&here, 1, __ATOMIC_SEQ_CST) == 4) { here = 0; __atomic_store_n(&round_no, n + 1, __ATOMIC_SEQ_CST); }
        else while (__atomic_load_n(&round_no, __ATOMIC_SEQ_CST) == n) __builtin_ia32_pause();
    }
}
int main(void) {
    if (mmap(AT, 4 * EACH * 4096, 3, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED, -1, 0) != AT) return 1;
    pthread_t t;
    for (long i = 0; i < 4; i++) pthread_create(&t, 0, count, (void *)i);
    for (;;) pause();
}
