// A user with very many pipes gets small ones, but of two pages and not one: make's job server and its like keep a few bytes in a
// pipe, read one and write it back, and must never find it full. A page is free only when it was read to its end, so with one
// page the pipe would be full after 4096 bytes went through, with hardly a byte in it. Started as root; run here and on Linux.
#include "t.h"
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    struct rlimit r = {4096, 4096};
    P(setrlimit(RLIMIT_NOFILE, &r));
    P(setresgid(12345, 12345, 12345));
    P(setresuid(12345, 12345, 12345));
    int p[2], n = 0;
    while (n < 1100 && !pipe2(p, O_NONBLOCK)) n++;
    printf("%d pipes\n", n);
    // How small depends on the limits, which may be others on the host.
    printf("two pages at least: %d\n", fcntl(p[1], F_GETPIPE_SZ) >= 8192);
    char c;
    P(write(p[1], "+++", 3));
    for (n = 0; n < 20000; n++)
        if (read(p[0], &c, 1) != 1 || write(p[1], &c, 1) != 1) break;
    printf("%d tokens taken and given back\n", n);
    return 0;
}
