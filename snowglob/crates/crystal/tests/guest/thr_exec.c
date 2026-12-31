// execve by a thread that is not the leader closes what is marked close-on-exec. A child holds the same files, so that a
// wrong count can't hide a mark that was not looked at.
#define _GNU_SOURCE
#include <fcntl.h>
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/wait.h>
#include <unistd.h>
static char num[16];
static void *go(void *x) {
    char *v[] = {"/proc/self/exe", num, 0}, *e[] = {0};
    execve(v[0], v, e);
    return x;
}
int main(int n, char **v) {
    if (n > 1) {
        char s[16] = "";
        int r = pread(100, s, 9, 0);
        printf("marked: %d, read %d %s; not marked: %d\n", fcntl(100, F_GETFD), r, s, fcntl(101, F_GETFD));
        fflush(stdout);
        kill(atoi(v[1]), SIGKILL); wait(0);
        return 0;
    }
    int d = open("/tmp_exec", O_CREAT | O_TRUNC | O_RDWR, 0600);
    write(d, "secret...", 9);
    unlink("/tmp_exec");
    dup3(d, 100, O_CLOEXEC); dup3(d, 101, 0); close(d);
    pid_t k = fork();
    if (!k) for (;;) pause();
    sprintf(num, "%d", k);
    pthread_t t;
    pthread_create(&t, 0, go, 0);
    pthread_join(t, 0);
    return 1;
}
