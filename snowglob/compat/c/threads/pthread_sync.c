// mutexes, condition variables, rwlocks, barriers, once, thread-specific data, join and detach
#include "t.h"
#include <pthread.h>
static pthread_mutex_t m = PTHREAD_MUTEX_INITIALIZER; static pthread_cond_t cv = PTHREAD_COND_INITIALIZER; static pthread_barrier_t bar; static pthread_once_t once = PTHREAD_ONCE_INIT; static pthread_key_t key; static pthread_rwlock_t rw = PTHREAD_RWLOCK_INITIALIZER;
static long n; static int turn, onces, dtors, serial; static __thread int tls = 7;
static void o(void) { onces++; } static void d(void *p) { __sync_fetch_and_add(&dtors, 1); }
static void *add(void *a) { pthread_once(&once, o); pthread_setspecific(key, a); tls += (long)a; for (int i = 0; i < 20000; i++) { pthread_mutex_lock(&m); n++; pthread_mutex_unlock(&m); } if (pthread_barrier_wait(&bar) == PTHREAD_BARRIER_SERIAL_THREAD) __sync_fetch_and_add(&serial, 1); return (void *)(long)tls; }
static void *pong(void *a) { for (int i = 0; i < 500; i++) { pthread_mutex_lock(&m); while (turn != 1) pthread_cond_wait(&cv, &m); turn = 0; pthread_cond_broadcast(&cv); pthread_mutex_unlock(&m); } return 0; }
static void *try(void *a) { return (void *)(long)pthread_mutex_trylock(a); }
static void *tryrw(void *a) { long r = pthread_rwlock_trywrlock(&rw) * 1000; int q = pthread_rwlock_tryrdlock(&rw); if (!q) pthread_rwlock_unlock(&rw); return (void *)(r + q); }
static void *ex(void *a) { pthread_exit((void *)55L); }
int main(void) {
    pthread_t t[8]; void *r; long sum = 0; pthread_barrier_init(&bar, 0, 8); pthread_key_create(&key, d);
    for (long i = 0; i < 8; i++) PT(pthread_create(&t[i], 0, add, (void *)(i + 1))); for (int i = 0; i < 8; i++) { pthread_join(t[i], &r); sum += (long)r; } R(n); R(onces); R(serial); R(sum); R(tls); R(dtors);
    pthread_create(t, 0, pong, 0); for (int i = 0; i < 500; i++) { pthread_mutex_lock(&m); turn = 1; pthread_cond_broadcast(&cv); while (turn) pthread_cond_wait(&cv, &m); pthread_mutex_unlock(&m); } pthread_join(t[0], 0); out("ping-pong done\n");
    pthread_mutex_lock(&m); struct timespec ts; clock_gettime(CLOCK_REALTIME, &ts); ts.tv_nsec += 20000000; if (ts.tv_nsec >= 1000000000) { ts.tv_nsec -= 1000000000; ts.tv_sec++; } PT(pthread_cond_timedwait(&cv, &m, &ts)); pthread_create(t, 0, try, &m); pthread_join(t[0], &r); out("%s\n", ename((long)r)); PT(pthread_mutex_timedlock(&m, &ts)); pthread_mutex_unlock(&m);
    pthread_mutexattr_t a; pthread_mutexattr_init(&a); pthread_mutexattr_settype(&a, PTHREAD_MUTEX_ERRORCHECK); pthread_mutex_t e; pthread_mutex_init(&e, &a); PT(pthread_mutex_lock(&e)); PT(pthread_mutex_lock(&e)); PT(pthread_mutex_unlock(&e)); PT(pthread_mutex_unlock(&e));
    pthread_mutexattr_settype(&a, PTHREAD_MUTEX_RECURSIVE); pthread_mutex_init(&e, &a); PT(pthread_mutex_lock(&e)); PT(pthread_mutex_lock(&e)); PT(pthread_mutex_unlock(&e)); PT(pthread_mutex_unlock(&e));
    pthread_rwlock_rdlock(&rw); pthread_create(t, 0, tryrw, 0); pthread_join(t[0], &r); OK((long)r == EBUSY * 1000L); pthread_rwlock_unlock(&rw); pthread_rwlock_wrlock(&rw); pthread_create(t, 0, tryrw, 0); pthread_join(t[0], &r); OK((long)r == EBUSY * 1000L + EBUSY); pthread_rwlock_unlock(&rw);
    pthread_create(t, 0, ex, 0); PT(pthread_join(t[0], &r)); R(r);
    return 0;
}
