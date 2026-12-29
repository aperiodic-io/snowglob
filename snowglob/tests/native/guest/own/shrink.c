// A long write to the host goes on in steps, and each looks at the list of pieces again, which another thread may have shortened: to less
// than has gone out already. Linux read the list once. The call ends all the same; else this thread runs in the kernel for ever.
#include <pthread.h>
#include <stdio.h>
#include <string.h>
#include <sys/uio.h>
#include <time.h>
#include <unistd.h>
static volatile struct iovec v[1];
static volatile int stop, after;
static void *shorter(void *p) {
    while (!stop)
        if (v[0].iov_len > 1) {
            for (volatile int i = 0; i < after; i++);
            v[0].iov_len = 1;
        }
    return 0;
}
int main(void) {
    static char b[2 << 20];
    memset(b, '\n', sizeof b);
    pthread_t t;
    int cut = 0;
    v[0].iov_base = b, v[0].iov_len = sizeof b;
    alarm(30); // ends it when it hangs: the test fails
    pthread_create(&t, 0, shorter, 0);
    for (int i = 0; i < 20; i++) {
        after = i * 10000;
        v[0].iov_len = sizeof b;
        ssize_t n = writev(1, (struct iovec *)v, 1);
        if (n <= 0) return fprintf(stderr, "WRONG shrink: writev gave %zd\n", n), 1;
        cut += n > 1 && n < (ssize_t)sizeof b;
    }
    stop = 1;
    pthread_join(t, 0);
    return fprintf(stderr, "ok shrink: 20 writes ended, %d of them early\n", cut), 0;
}
