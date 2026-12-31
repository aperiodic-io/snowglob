// The leader ends first (pthread_exit); the others go on, with what they have open and their folder.
#define _GNU_SOURCE
#include <fcntl.h>
#include <pthread.h>
#include <sched.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>
static int d; static pthread_t lead;
static void *rest(void *x) {
    char s[256] = "", c[256] = "";
    pthread_join(lead, 0);
    printf("read %d %s\n", (int)pread(d, s, 9, 0), s);
    getcwd(c, sizeof c);
    printf("cwd %s\n", c);
    pid_t k = fork();
    if (!k) { memset(s, 0, sizeof s); int n = pread(d, s, 9, 0); printf("child read %d %s\n", n, s); fflush(stdout); _exit(0); }
    int st; waitpid(k, &st, 0);
    printf("child ended %d\n", st);
    fflush(stdout);
    _exit(0);
}
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    mkdir("/tmp", 0777); chdir("/tmp");
    d = open("/tmp/tld", O_CREAT | O_TRUNC | O_RDWR, 0600); write(d, "leader...", 9);
    lead = pthread_self();
    pthread_t t; pthread_create(&t, 0, rest, 0);
    pthread_exit(0);
}
