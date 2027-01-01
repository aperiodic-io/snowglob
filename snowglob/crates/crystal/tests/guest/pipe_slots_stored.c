// Pipes whose pages are filled, read and marked in different ways, and a writer that waits for a page. Between the steps the
// machine may be stored and read back (a byte on stdin starts each), and the pipes go on as they would have.
#include "t.h"
static int p[2], q[2], full[2];
static long wrote;
static void *waits(void *x) {
    __atomic_store_n(&wrote, write(full[1], "0123456789", 10), __ATOMIC_SEQ_CST);
    return x;
}
static int writable(int fd) { return poll(&(struct pollfd){fd, POLLOUT, 0}, 1, 0); }
static void step(void) { char c; fflush(stdout); if (read(0, &c, 1) != 1) _exit(1); }
static int freed(int fd) { int n = 0, src = memfd_create("s", 0); write(src, "s", 1); while (splice(src, &(loff_t){0}, fd, 0, 1, SPLICE_F_NONBLOCK) == 1) n++; close(src); return n; }
int main(void) {
    static char b[1 << 17];
    int src = memfd_create("src", 0);
    write(src, "abcdefgh", 8);
    pipe2(p, O_NONBLOCK), pipe2(q, O_NONBLOCK | O_DIRECT), pipe2(full, O_DIRECT);
    // A page that is written to 4000 and read to 3990: 96 more bytes fit, not 97.
    write(p[1], b, 4000), read(p[0], b, 3990);
    write(q[1], "packet", 6), write(q[1], "two", 3);
    fcntl(q[1], F_SETFL, O_NONBLOCK);
    write(q[1], "plain", 5);
    for (int i = 0; i < 8; i++) splice(src, &(loff_t){i}, full[1], 0, 1, 0);
    for (int i = 0; i < 8; i++) write(full[1], "pq", 2);
    pthread_t t;
    pthread_create(&t, 0, waits, 0);
    usleep(50000);
    printf("full: writable %d, wrote %ld\n", writable(full[1]), wrote);
    step();
    P(write(p[1], b, 96));
    P(write(p[1], b, 1));
    P(write(q[1], "more", 4));
    P(write(full[1], "", 0));
    P(splice(src, &(loff_t){0}, full[1], 0, 1, SPLICE_F_NONBLOCK));
    step();
    P(read(q[0], b, 4));
    P(read(q[0], b, 100));
    P(read(q[0], b, 100));
    P(read(full[0], b, 1));
    pthread_join(t, 0);
    printf("the writer went on: %ld, writable %d\n", wrote, writable(full[1]));
    step();
    printf("free %d\n", freed(p[1]));
    fcntl(full[0], F_SETFL, O_NONBLOCK);
    for (long n; (n = read(full[0], b, 100)) > 0;) printf("read %ld %.*s\n", n, (int)n, b);
    printf("end\n");
    return 0;
}
