/* One call must move everything on blocking descriptors. Argument: which descriptor to flood. */
#include "t.h"
#include <arpa/inet.h>
#include <sys/sendfile.h>
#include <sys/uio.h>
enum { N = 3 * 1024 * 1024 + 123 };
static unsigned char b[N];
static unsigned sum(unsigned h, unsigned char *p, int n) { while (n--) h = h * 31 + *p++; return h; }
static void drain(int fd, long want) {
    unsigned h = 0; long n = 0; int k; static unsigned char r[70000];
    while ((k = read(fd, r, sizeof r)) > 0) { h = sum(h, r, k); n += k; }
    unsigned e = 0; for (long i = 0; i < want / N; i++) e = sum(e, b, N);
    fprintf(stderr, "got %ld of %ld, %s\n", n, want, h == e ? "right" : "WRONG");
}
static void alrm(int s) {}
int main(int c, char **v) {
    for (int i = 0; i < N; i++) b[i] = i * 7 + (i >> 11);
    struct iovec io[2] = {{b, 1000}, {b + 1000, N - 1000}}; struct msghdr m = {.msg_iov = io, .msg_iovlen = 2};
    int f = open("/tmp/big", O_RDWR | O_CREAT | O_TRUNC, 0600); fprintf(stderr, "file %zd\n", write(f, b, N));
    if (c > 1) { /* to the host */
        fprintf(stderr, "write %zd\n", write(1, b, N)); fprintf(stderr, "writev %zd\n", writev(1, io, 2));
        off_t o = 0; fprintf(stderr, "sendfile %zd\n", sendfile(1, f, &o, N)); return 0;
    }
    for (int kind = 0; kind < 2; kind++) {
        int p[2]; if (kind) socketpair(AF_UNIX, SOCK_STREAM, 0, p); else pipe(p);
        pid_t k = fork(); if (!k) { close(p[1]); drain(p[0], (kind ? 4L : 3L) * N); _exit(0); } close(p[0]);
        fprintf(stderr, "write %zd\n", write(p[1], b, N)); fprintf(stderr, "writev %zd\n", writev(p[1], io, 2));
        /* Linux stops when a pipe fills; snowglob sends everything. */
        off_t o = 0; while (o < N && sendfile(p[1], f, &o, N - o) > 0) {} fprintf(stderr, "sendfile %ld\n", (long)o); if (kind) fprintf(stderr, "sendmsg %zd\n", sendmsg(p[1], &m, 0));
        close(p[1]); waitpid(k, 0, 0);
    }
    lseek(f, 0, 0); memset(b, 0, 9); fprintf(stderr, "read %zd\n", read(f, b, N)); lseek(f, 0, 0); fprintf(stderr, "readv %zd\n", readv(f, io, 2));
    /* Short counts are right when interrupted and when non-blocking. */
    struct sigaction a = {.sa_handler = alrm, .sa_flags = SA_RESTART}; sigaction(SIGALRM, &a, 0); int p[2]; pipe(p);
    ualarm(20000, 0); fprintf(stderr, "interrupted %zd\n", write(p[1], b, N)); char x[65536]; read(p[0], x, 65536);
    fcntl(p[1], F_SETFL, O_NONBLOCK); fprintf(stderr, "non-blocking %zd\n", write(p[1], b, N));
    return 0;
}
