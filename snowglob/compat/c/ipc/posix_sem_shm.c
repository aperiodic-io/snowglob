// POSIX semaphores, unnamed and named, and shm_open objects, between processes
#include "t.h"
#include <semaphore.h>
int main(void) {
    int v; sem_t *s = mmap(0, 4096, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS, -1, 0); R(sem_init(s, 1, 1)); R(sem_wait(s)); R(sem_trywait(s)); struct timespec t; clock_gettime(CLOCK_REALTIME, &t); R(sem_timedwait(s, &t)); R(sem_post(s)); R(sem_post(s)); R(sem_getvalue(s, &v)); R(v); sem_wait(s); sem_wait(s);
    pid_t p = MUST(fork()); if (!p) { ms(20); sem_post(s); _exit(0); } R(sem_wait(s)); reap("poster", p); R(sem_init(s, 0, -1)); R(sem_destroy(s));
    OK(sem_open("/none", 0) == SEM_FAILED); out("%s\n", ename(errno)); sem_t *n = sem_open("/named", O_CREAT | O_EXCL, 0600, 0); OK(n != SEM_FAILED); OK(sem_open("/named", O_CREAT | O_EXCL, 0600, 0) == SEM_FAILED); out("%s\n", ename(errno)); p = MUST(fork()); if (!p) { sem_t *c = sem_open("/named", 0); if (c == SEM_FAILED) _exit(1); sem_post(c); sem_close(c); _exit(0); } R(sem_wait(n)); reap("child", p); R(sem_unlink("/named")); R(sem_unlink("/named")); R(sem_post(n)); R(sem_close(n));
    int f = MUST(shm_open("/obj", O_CREAT | O_RDWR | O_EXCL, 0600)); R(fcntl(f, F_GETFD)); R(ftruncate(f, 5000)); char *m = mmap(0, 5000, PROT_READ | PROT_WRITE, MAP_SHARED, f, 0); p = MUST(fork()); if (!p) { int g = MUST(shm_open("/obj", O_RDWR, 0)); char *c = mmap(0, 5000, PROT_READ | PROT_WRITE, MAP_SHARED, g, 0); strcpy(c, "through shm"); _exit(0); } reap("child", p); out("%s\n", m); R(shm_open("/obj", O_CREAT | O_EXCL | O_RDWR, 0600)); struct stat st; R(stat("/dev/shm/obj", &st)); R(st.st_size); R(shm_unlink("/obj")); R(shm_unlink("/obj")); out("%s\n", m);
    return 0;
}
