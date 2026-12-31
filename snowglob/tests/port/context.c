// A native reference for a future guest run. No assumptions about the signal frame layout.
#define _GNU_SOURCE
#include <fenv.h>
#include <pthread.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

static pthread_barrier_t ready;
static _Thread_local volatile sig_atomic_t tag, seen;
static _Thread_local unsigned char alt[128 * 1024];

static void observe(int signo) {
    volatile sig_atomic_t local = signo;
    uintptr_t offset = (uintptr_t)&local - (uintptr_t)alt;
    if (offset < sizeof alt)
        seen = tag;
}

static void *check(void *arg) {
    int mode = *(int *)arg;
    tag = mode == FE_UPWARD ? 1 : 2;
    stack_t stack = {.ss_sp = alt, .ss_size = sizeof alt};
    if (sigaltstack(&stack, NULL) || fesetround(mode))
        exit(1);
    // Both threads must have their own stack, rounding mode and tag live together.
    int rc = pthread_barrier_wait(&ready);
    if (rc && rc != PTHREAD_BARRIER_SERIAL_THREAD)
        exit(1);
    if (raise(SIGUSR1) || seen != tag || fegetround() != mode)
        exit(1);
    return NULL;
}

int main(void) {
    struct sigaction action = {.sa_handler = observe, .sa_flags = SA_ONSTACK};
    sigemptyset(&action.sa_mask);
    if (sigaction(SIGUSR1, &action, NULL) || pthread_barrier_init(&ready, NULL, 2))
        return 1;
    pthread_t thread;
    int up = FE_UPWARD, down = FE_DOWNWARD;
    if (pthread_create(&thread, NULL, check, &up))
        return 1;
    check(&down);
    if (pthread_join(thread, NULL))
        return 1;
    puts("two threads: alternate stacks, thread-local values and rounding modes agree");
    return 0;
}
