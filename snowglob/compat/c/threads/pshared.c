// process-shared mutex and condition variable, fork from a thread, pthread_atfork
#include "t.h"
#include <pthread.h>
struct s { pthread_mutex_t m; pthread_cond_t c; int n; };
static void *forker(void *a) { pid_t p = fork(); if (!p) _exit(syscall(SYS_gettid) == getpid() ? 31 : 32); int st; waitpid(p, &st, 0); return (void *)(long)WEXITSTATUS(st); }
static int before, parent, child; static void a(void) { before++; } static void b(void) { parent++; } static void c(void) { child++; }
int main(void) {
    struct s *s = mmap(0, sizeof *s, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS, -1, 0); pthread_mutexattr_t ma; pthread_condattr_t ca; pthread_mutexattr_init(&ma); pthread_condattr_init(&ca);
    PT(pthread_mutexattr_setpshared(&ma, PTHREAD_PROCESS_SHARED)); PT(pthread_condattr_setpshared(&ca, PTHREAD_PROCESS_SHARED)); pthread_mutex_init(&s->m, &ma); pthread_cond_init(&s->c, &ca);
    for (int i = 0; i < 4; i++) if (!MUST(fork())) { for (int k = 0; k < 2000; k++) { pthread_mutex_lock(&s->m); s->n++; pthread_mutex_unlock(&s->m); } pthread_mutex_lock(&s->m); s->n++; pthread_cond_signal(&s->c); pthread_mutex_unlock(&s->m); _exit(0); }
    pthread_mutex_lock(&s->m); while (s->n < 8004) pthread_cond_wait(&s->c, &s->m); pthread_mutex_unlock(&s->m); while (wait(0) > 0) {} R(s->n);
    pid_t p;pthread_t t; void *r; pthread_create(&t, 0, forker, 0); pthread_join(t, &r); R(r); pthread_atfork(a, b, c); p = MUST(fork()); if (!p) _exit(before * 100 + parent * 10 + child); reap("atfork child", p); out("%d %d %d\n", before, parent, child);
    return 0;
}
