// execve and exit_group with other threads running; many short-lived threads; thread stacks
#include "t.h"
#include <pthread.h>
static void *spin(void *a) { for (;;) ms(1); } static void *ex(void *a) { char *v[] = {"self", "again", 0}; execv("/proc/self/exe", v); return 0; }
static void *one(void *a) { volatile char b[30000]; b[0] = 1; b[29999] = 2; __sync_fetch_and_add((int *)a, b[0]); return 0; }
int main(int c, char **v) {
    if (c > 1) { int n = 0; char b[64]; FILE *f = fopen("/proc/self/status", "r"); while (f && fgets(b, 64, f)) sscanf(b, "Threads: %d", &n); out("after exec: threads %d, leader %s\n", n, syscall(SYS_gettid) == getpid() ? "yes" : "no"); return 8; }
    pthread_t t; pid_t p = MUST(fork()); if (!p) { for (int i = 0; i < 3; i++) pthread_create(&t, 0, spin, 0); pthread_create(&t, 0, ex, 0); pause(); } reap("exec from a thread", p);
    p = MUST(fork()); if (!p) { for (int i = 0; i < 3; i++) pthread_create(&t, 0, spin, 0); ms(10); exit(6); } reap("exit with threads", p);
    p = MUST(fork()); if (!p) { for (int i = 0; i < 3; i++) pthread_create(&t, 0, spin, 0); ms(10); *(volatile int *)8 = 1; } reap("fault with threads", p);
    p = MUST(fork()); if (!p) { for (int i = 0; i < 3; i++) pthread_create(&t, 0, spin, 0); pause(); } ms(30); kill(p, SIGTERM); reap("killed with threads", p);
    int n = 0; for (int i = 0; i < 500; i++) { if (pthread_create(&t, 0, one, &n)) { out("create failed\n"); break; } pthread_join(t, 0); } R(n);
    pthread_t many[100]; pthread_attr_t a; pthread_attr_init(&a); pthread_attr_setstacksize(&a, 128 << 10); n = 0; for (int i = 0; i < 100; i++) MUST(-pthread_create(&many[i], &a, one, &n) ? -1 : 0); for (int i = 0; i < 100; i++) pthread_join(many[i], 0); R(n);
    return 0;
}
