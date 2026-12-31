#include "t.h"

struct splice_arg {
    int in;
    int out;
    long r;
    int e;
};

static void *splice_wait(void *p) {
    struct splice_arg *a = p;
    errno = 0;
    a->r = splice(a->in, 0, a->out, 0, 1, 0);
    a->e = errno;
    return 0;
}

static void show(const char *name, int fd) {
    char b = 0;
    errno = 0;
    long r = read(fd, &b, 1);
    printf("%s = %ld %s %c\n", name, r, r < 0 ? strerrorname_np(errno) : "", b);
}

int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    alarm(10);
    int in[2], old[2], new[2];
    P(pipe(in));
    P(pipe(old));
    P(pipe(new));
    P(fcntl(old[0], F_SETFL, O_NONBLOCK));
    P(fcntl(new[0], F_SETFL, O_NONBLOCK));
    struct splice_arg a = {.in = in[0], .out = old[1]};
    pthread_t t;
    P(pthread_create(&t, 0, splice_wait, &a));
    usleep(100000);
    P(dup2(new[1], old[1]));
    P(close(new[1]));
    P(write(in[1], "O", 1));
    P(pthread_join(t, 0));
    printf("splice = %ld %s\n", a.r, a.r < 0 ? strerrorname_np(a.e) : "");
    show("old output", old[0]);
    show("new output", new[0]);
    close(in[0]);
    close(in[1]);
    close(old[0]);
    close(old[1]);
    close(new[0]);
    return 0;
}
