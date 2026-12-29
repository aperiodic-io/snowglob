// cancellation with cleanup handlers, pthread_kill, per-thread masks, process-directed signals, ids
#include "t.h"
#include <pthread.h>
#include <semaphore.h>
static sem_t up; static volatile int cleaned, got; static __thread int me; static volatile int gotby;
static void cl(void *a) { cleaned += (long)a; } static void h(int s) { got++; gotby = me; }
static void *sleeper(void *a) { pthread_cleanup_push(cl, (void *)1L); pthread_cleanup_push(cl, (void *)10L); sem_post(&up); for (;;) sleep(100); pthread_cleanup_pop(0); pthread_cleanup_pop(0); return 0; }
static void *spin(void *a) { pthread_setcanceltype(PTHREAD_CANCEL_ASYNCHRONOUS, 0); sem_post(&up); for (;;) {} }
static void *no(void *a) { int o; pthread_setcancelstate(PTHREAD_CANCEL_DISABLE, &o); sem_post(&up); ms(30); pthread_setcancelstate(PTHREAD_CANCEL_ENABLE, 0); pthread_testcancel(); return (void *)1L; }
static void *target(void *a) { me = 2; sigset_t s; sigemptyset(&s); sigaddset(&s, SIGUSR1); if (a) pthread_sigmask(SIG_BLOCK, &s, 0); sem_post(&up); if (a) { int g; ms(1); sigwait(&s, &g); return (void *)(long)g; } while (!got) ms(1); return 0; }
static void *ids(void *a) { return (void *)(long)((getpid() == *(int *)a) + 2 * (syscall(SYS_gettid) != getpid())); }
int main(void) {
    pthread_t t; void *r; sem_init(&up, 0, 0); signal(SIGUSR1, h); me = 1;
    pthread_create(&t, 0, sleeper, 0); sem_wait(&up); PT(pthread_cancel(t)); pthread_join(t, &r); OK(r == PTHREAD_CANCELED); R(cleaned);
    pthread_create(&t, 0, spin, 0); sem_wait(&up); PT(pthread_cancel(t)); pthread_join(t, &r); OK(r == PTHREAD_CANCELED);
    pthread_create(&t, 0, no, 0); sem_wait(&up); PT(pthread_cancel(t)); pthread_join(t, &r); OK(r == PTHREAD_CANCELED);
    pthread_create(&t, 0, target, 0); sem_wait(&up); PT(pthread_kill(t, SIGUSR1)); pthread_join(t, 0); R(got); R(gotby);
    got = 0; pthread_create(&t, 0, target, (void *)1L); sem_wait(&up); kill(getpid(), SIGUSR1); while (!got) ms(1); R(gotby); PT(pthread_kill(t, SIGUSR1)); pthread_join(t, &r); out("%s\n", sname((long)r));
    int p = getpid(); pthread_create(&t, 0, ids, &p); pthread_join(t, &r); R(r); OK(syscall(SYS_gettid) == getpid()); PT(pthread_kill(pthread_self(), 0)); R(syscall(SYS_tgkill, getpid(), 99999999, 0)); R(syscall(SYS_tgkill, -1, 1, 0));
    return 0;
}
