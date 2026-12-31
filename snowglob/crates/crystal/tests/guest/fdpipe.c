#include "t.h"

struct read_arg {
    int fd;
    char b;
    long r;
    int e;
};

static void *read_wait(void *p) {
    struct read_arg *a = p;
    errno = 0;
    a->r = read(a->fd, &a->b, 1);
    a->e = errno;
    return 0;
}

int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    alarm(10);
    int p[2];
    P(pipe(p));
    struct read_arg a = {.fd = p[0]};
    pthread_t t;
    P(pthread_create(&t, 0, read_wait, &a));
    usleep(100000);
    P(close(p[0]));
    P(close(p[1]));
    P(pthread_join(t, 0));
    printf("pipe read = %ld %s\n", a.r, a.r < 0 ? strerrorname_np(a.e) : "");
    return 0;
}
