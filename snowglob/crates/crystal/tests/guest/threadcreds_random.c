// creds_random's calls, made by several threads of one process in turns. After each one every thread says who it is:
// only the one that called may have changed.
#define main single_main
#include "creds_random.c"
#undef main
#include <pthread.h>
#include <semaphore.h>
#define THREADS 3
static sem_t go[THREADS], done;
static long err;
static unsigned long state;
static int call;
static void *worker(void *arg) {
    long me = (long)arg;
    for (;;) {
        sem_wait(&go[me]);
        // Whose turn it is takes a step or only looks.
        if (call < 0) err = step(&call);
        state = hash();
        sem_post(&done);
    }
    return 0;
}
static void *born(void *arg) { return (void *)hash(); }
static unsigned long ask(long who, int do_step) {
    call = do_step ? -1 : 0;
    sem_post(&go[who]);
    sem_wait(&done);
    return state;
}
int main(void) {
    for (int i = 0; i < N; i++) mask |= 1u << HAVE[i];
    for (int run = 0; run < 100; run++) {
        fflush(stdout);
        if (!fork()) {
            seed = run * 2654435761u + 11;
            for (int c = 0; c <= 40; c++)
                if (!(mask >> c & 1)) prctl(PR_CAPBSET_DROP, c, 0, 0, 0);
            gid_t g[1] = {0};
            syscall(SYS_setgroups, 1, g);
            struct __user_cap_data_struct d[2] = {{mask, mask, 0}};
            syscall(SYS_capset, &head, d);
            sem_init(&done, 0, 0);
            pthread_t t[THREADS];
            for (long i = 0; i < THREADS; i++) sem_init(&go[i], 0, 0), pthread_create(&t[i], 0, worker, (void *)i);
            unsigned long all = 0;
            for (int s = 0; s < 40; s++) {
                long who = rnd(THREADS);
                ask(who, 1);
                long e = err;
                int what = call;
                unsigned long h[THREADS];
                for (long i = 0; i < THREADS; i++) h[i] = ask(i, 0), all = all * 31 + h[i] + e;
                if (run < 8)
                    printf("run %d step %d thread %ld call %d errno %ld states %lx %lx %lx\n", run, s, who, what, e, h[0] & 0xffffff,
                           h[1] & 0xffffff, h[2] & 0xffffff);
            }
            // A thread made now takes after its maker, which is the first one.
            pthread_t b;
            void *r;
            pthread_create(&b, 0, born, 0), pthread_join(b, &r);
            printf("run %d: %lx, born %lx first %lx\n", run, all, (unsigned long)r & 0xffffff, hash() & 0xffffff);
            fflush(stdout);
            _exit(0);
        }
        wait(0);
    }
    return 0;
}
