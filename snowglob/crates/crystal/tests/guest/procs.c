#include "t.h"
static pthread_mutex_t mu = PTHREAD_MUTEX_INITIALIZER; static pthread_cond_t cv = PTHREAD_COND_INITIALIZER; static int turn, total;
static void *w(void *a) { for (int i = 0; i < 200; i++) { pthread_mutex_lock(&mu); while (turn != (long)a) pthread_cond_wait(&cv, &mu); turn = (turn + 1) % 4; total++; pthread_cond_broadcast(&cv); pthread_mutex_unlock(&mu); } return a; }
static void *spin(void *a) { for (int i = 0; i < 100000; i++) __atomic_add_fetch((int *)a, 1, __ATOMIC_SEQ_CST); return 0; }
int main(int c, char **v) {
    setvbuf(stdout, 0, _IONBF, 0);
    pthread_t t[4]; for (long i = 0; i < 4; i++) pthread_create(t + i, 0, w, (void *)i); for (int i = 0; i < 4; i++) { void *r; pthread_join(t[i], &r); P((long)r); } P(total);
    int n = 0; for (int i = 0; i < 4; i++) pthread_create(t + i, 0, spin, &n); for (int i = 0; i < 4; i++) pthread_join(t[i], 0); P(n);
    sem_t *s = mmap(0, 4096, 3, MAP_SHARED | MAP_ANONYMOUS, -1, 0); int *x = (int *)(s + 3); sem_init(s, 1, 0); sem_init(s + 1, 1, 0);
    if (!fork()) { for (int i = 0; i < 50; i++) { sem_wait(s); ++*x; sem_post(s + 1); } _exit(3); } for (int i = 0; i < 50; i++) { sem_post(s); sem_wait(s + 1); } int st; wait(&st); P(st); P(*x);
    struct timespec ts; clock_gettime(CLOCK_REALTIME, &ts); ts.tv_nsec += 1000000; if (ts.tv_nsec >= 1000000000) { ts.tv_nsec -= 1000000000; ts.tv_sec++; } P(sem_timedwait(s, &ts));
    int id = shmget(IPC_PRIVATE, 10000, IPC_CREAT | 0600); int *a = shmat(id, 0, 0); a[0] = 7; if (!fork()) { a[0]++; int *b = shmat(id, 0, 0); b[1] = 9; _exit(0); } wait(0); P(a[0]); P(a[1]); struct shmid_ds ds; P(shmctl(id, IPC_STAT, &ds)); P(ds.shm_nattch); P(ds.shm_segsz); P(shmctl(id, IPC_RMID, 0)); P(shmctl(id, IPC_STAT, &ds)); P(shmdt(a)); P(shmctl(id, IPC_STAT, &ds)); P(shmdt(a)); P(shmget(12345, 100, 0)); P(shmget(12345, 0, IPC_CREAT));
    int priv = 1; if (!fork()) { priv = 2; _exit(0); } wait(0); P(priv);
    if (!fork()) { P(setpgid(0, 0)); P(getpgrp() == getpid()); P(setsid()); _exit(0); } wait(0); if (!fork()) { P(setsid() == getpid()); P(getsid(0) == getpid()); _exit(0); } wait(0);
    if (!vfork()) _exit(4); wait(&st); P(st); char *no[] = {"x", 0}; P(execve("/nonexistent", no, 0)); P(execve("/dev/null", no, 0)); P(execve("/", no, 0));
    P(waitpid(-1, 0, WNOHANG)); pid_t k = fork(); if (!k) pause(); P(waitpid(k, &st, WNOHANG)); kill(k, 9); siginfo_t si; P(waitid(P_PID, k, &si, WEXITED | WNOWAIT)); P(si.si_code); P(si.si_status); P(waitpid(k, &st, 0) == k);
    // Each waits for the other, not for a time: on a busy host, saved again and again, 30 ms took longer than 90.
    int o[2]; pipe(o); if (!fork()) { int pp = getpid(); if (!fork()) { for (int i = 0; i < 10000 && getppid() == pp; i++) usleep(1000); P(getppid() != pp); _exit(0); } _exit(0); } wait(0); close(o[1]); char eof; read(o[0], &eof, 1); close(o[0]);
    struct rlimit rl; P(getrlimit(RLIMIT_NOFILE, &rl)); rl.rlim_cur = 20; P(setrlimit(RLIMIT_NOFILE, &rl)); int f; while ((f = dup(0)) >= 0) n = f; P(n); P(dup(0));
    P(syscall(9999)); P(sysconf(_SC_PAGESIZE)); P(umask(022)); P(umask(077));
    char *p = mmap(0, 1 << 20, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0); p[5000] = 1; p = mremap(p, 1 << 20, 4 << 20, MREMAP_MAYMOVE); P(p[5000]); P(p[(4 << 20) - 1]); P(madvise(p, 8192, MADV_DONTNEED)); P(p[5000]); P(mprotect(p + 1, 5, 1)); P(munmap(p, 4 << 20)); P(mprotect(p, 4096, 1)); void *b0 = sbrk(0); P(sbrk(100000) == b0); P(sbrk(-100000) != (void *)-1); P(sbrk(0) == b0);
}
