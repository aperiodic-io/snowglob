// A thread that ends takes nothing from the others: their descriptor keeps its file, and no other file takes its place.
// A child holds stdout, so that the output survives a wrong count.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>
static void put(const char *f, const char *s) { int d = open(f, O_CREAT | O_TRUNC | O_RDWR, 0600); write(d, s, strlen(s)); close(d); }
static void say(const char *what, int d) {
    char s[16] = "";
    int n = pread(d, s, 9, 0);
    printf("%s: %d %s %s\n", what, n, n < 0 ? strerror(errno) : "-", s);
}
static void *nothing(void *x) { return x; }
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    put("/tmp_mine", "mine....."); put("/tmp_other", "other....");
    pid_t k = fork();
    if (!k) for (;;) pause();
    int mine = open("/tmp_mine", O_RDONLY);
    pthread_t t;
    pthread_create(&t, 0, nothing, 0);
    pthread_join(t, 0);
    say("mine after a thread ended", mine);
    for (int i = 0; i < 4; i++) open("/tmp_other", O_RDONLY);
    say("mine after opening another file", mine);
    kill(k, SIGKILL); wait(0);
    unlink("/tmp_mine"); unlink("/tmp_other");
    return 0;
}
