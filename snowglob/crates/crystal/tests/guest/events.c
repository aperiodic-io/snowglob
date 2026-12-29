// eventfd takes 8 bytes from each place of a writev by itself: never a number put together from two, and never bytes behind a place.
#include "t.h"
static unsigned long n[4] = {0x1122334455667788, 3, 5, -1ul};
static void go(int fd, const char *what, struct iovec *v, int k) {
    unsigned long got = 0;
    errno = 0;
    long r = writev(fd, v, k);
    printf("%s = %ld %s", what, r, r == -1 ? strerrorname_np(errno) : "");
    r = read(fd, &got, 8);
    printf(", read %ld %lx\n", r, got);
}
static int fd2;
static void *later(void *x) {
    unsigned long got;
    usleep(100000);
    read(fd2, &got, 8);
    printf("first %lx\n", got);
    return x;
}
int main(void) {
    int fd = eventfd(0, EFD_NONBLOCK);
    char *c = (char *)n;
#define V(p, l) {(void *)(p), l}
#define G(...) do { struct iovec v[] = {__VA_ARGS__}; go(fd, #__VA_ARGS__, v, sizeof v / sizeof *v); } while (0)
    G(V(c, 8));
    G(V(c, 4), V(c + 4, 4));
    G(V(c, 4), V(c + 8, 4));
    G(V(c, 1), V(c + 1, 7));
    G(V(c, 0), V(c, 8));
    G(V(c, 8), V(c, 0));
    G(V(c + 8, 8), V(c + 16, 8));
    G(V(c + 8, 8), V(c, 0), V(c + 16, 8));
    G(V(c + 8, 8), V(c + 16, 4));
    G(V(c + 8, 8), V(c + 16, 4), V(c + 20, 4));
    G(V(c, 16));
    G(V(c, 7));
    G(V(c, 0));
    G(V(1, 8));
    G(V(c + 8, 8), V(1, 8));
    G(V(1, 4), V(c, 4));
    G(V(c + 24, 8));
    G(V(c + 8, 8), V(c + 24, 8));
    G(V(c + 8, 8), V(c + 8, 8), V(c + 8, 8));
    P(write(fd, c, 8));
    P(write(fd, c, 16));
    P(write(fd, c, 4));
    P(write(fd, c, 0));
    unsigned long most = -2ul, got[2] = {0};
    P(read(fd, got, 16));
    // The second number doesn't fit on top of the first.
    struct iovec v[] = {{&most, 8}, {&n[1], 8}}, half[] = {{got, 4}, {(char *)got + 12, 4}};
    go(fd, "too much", v, 2);
    P(write(fd, c, 8));
    P(readv(fd, half, 2));
    printf("%lx %lx\n", got[0], got[1]);
    // And with one that waits, the call goes on when there is room.
    fd2 = eventfd(0, 0);
    pthread_t t;
    pthread_create(&t, 0, later, 0);
    long r = writev(fd2, v, 2);
    pthread_join(t, 0);
    P(read(fd2, got, 8));
    printf("%ld %lx\n", r, got[0]);
    return 0;
}
