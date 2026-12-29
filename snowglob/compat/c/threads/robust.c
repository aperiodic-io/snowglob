// a robust process-shared mutex whose owner died: EOWNERDEAD, recovery, ENOTRECOVERABLE
#include "t.h"
#include <pthread.h>
struct s { pthread_mutex_t r; };
// with a time limit, so that a kernel without robust futexes fails instead of hanging
static int lock(pthread_mutex_t *m) { struct timespec t; clock_gettime(CLOCK_REALTIME, &t); t.tv_sec += 2; return pthread_mutex_timedlock(m, &t); }
int main(void) {
    struct s *s = mmap(0, sizeof *s, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS, -1, 0); pthread_mutexattr_t ma; pthread_mutexattr_init(&ma);
    PT(pthread_mutexattr_setpshared(&ma, PTHREAD_PROCESS_SHARED)); PT(pthread_mutexattr_setrobust(&ma, PTHREAD_MUTEX_ROBUST)); pthread_mutex_init(&s->r, &ma);
    pid_t p = MUST(fork()); if (!p) { pthread_mutex_lock(&s->r); _exit(0); } reap("owner", p); PT(lock(&s->r)); PT(pthread_mutex_consistent(&s->r)); PT(pthread_mutex_unlock(&s->r)); PT(lock(&s->r)); PT(pthread_mutex_unlock(&s->r));
    p = MUST(fork()); if (!p) { pthread_mutex_lock(&s->r); _exit(0); } reap("owner", p); PT(lock(&s->r)); PT(pthread_mutex_unlock(&s->r)); PT(lock(&s->r));
    return 0;
}
