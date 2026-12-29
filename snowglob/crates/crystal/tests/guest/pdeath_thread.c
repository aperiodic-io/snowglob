// The parent-death signal of a child comes when the thread that made it ends, not only when the whole process does;
// the end of another thread is none of its concern.
#define _GNU_SOURCE
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <sys/prctl.h>
#include <sys/wait.h>
#include <unistd.h>
static int ready[2], made;
static void *nothing(void *x) { return x; }
static int child(void) {
    int q = fork();
    if (!q) {
        prctl(PR_SET_PDEATHSIG, SIGKILL);
        write(ready[1], "r", 1);
        usleep(400000);
        _exit(7);
    }
    char c;
    read(ready[0], &c, 1);
    return q;
}
static void *maker(void *x) {
    made = child();
    return x;
}
static void say(const char *what, int q) {
    int st = 0;
    waitpid(q, &st, 0);
    printf("%s: %s %d\n", what, WIFSIGNALED(st) ? "killed by" : "exit", WIFSIGNALED(st) ? WTERMSIG(st) : WEXITSTATUS(st));
    fflush(stdout);
}
int main(void) {
    pipe(ready);
    pthread_t t;
    pthread_create(&t, 0, maker, 0), pthread_join(t, 0);
    say("its thread ended", made);
    int q = child();
    pthread_create(&t, 0, nothing, 0), pthread_join(t, 0);
    say("another thread ended", q);
    return 0;
}
