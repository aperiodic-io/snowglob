#include "t.h"

static int s[2];

static void *recv_wait(void *p) {
    char b;
    recv(s[0], &b, 1, 0);
    return 0;
}

int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    alarm(10);
    P(socketpair(AF_UNIX, SOCK_STREAM, 0, s));
    pthread_t t;
    P(pthread_create(&t, 0, recv_wait, 0));
    usleep(100000);
    puts("exit with a sleeper");
    exit(0);
}
