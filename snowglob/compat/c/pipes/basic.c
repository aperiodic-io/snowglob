// pipe data, EOF, EPIPE, SIGPIPE, atomic writes, capacity, O_NONBLOCK, FIONREAD, O_DIRECT packets
#include "t.h"
#include <sys/ioctl.h>
int main(void) {
    int p[2], n; char b[70000];
    R(pipe(p)); R(write(p[1], "hello", 5)); R(ioctl(p[0], FIONREAD, &n)); R(n);
    R(read(p[0], b, 3)); R(read(p[0], b, 100));
    R(write(p[0], "x", 1)); R(read(p[1], b, 1));
    R(fcntl(p[0], F_SETFL, O_NONBLOCK)); R(read(p[0], b, 1)); R(read(p[0], b, 0));
    R(fcntl(p[1], F_GETPIPE_SZ)); R(fcntl(p[1], F_SETFL, O_NONBLOCK));
    memset(b, 'z', sizeof b);
    R(write(p[1], b, 61440)); R(write(p[1], b, 4096)); R(write(p[1], b, 1)); R(write(p[1], b, 5000));
    long got = 0, k; while ((k = read(p[0], b, sizeof b)) > 0) got += k; R(got);
    R(write(p[1], b, 70000));
    R(close(p[1])); got = 0; while ((k = read(p[0], b, 1000)) > 0) got += k; R(got); R(k);
    MUST(pipe(p)); close(p[0]); signal(SIGPIPE, SIG_IGN); R(write(p[1], "x", 1));
    pid_t c = MUST(fork()); if (!c) { signal(SIGPIPE, SIG_DFL); write(p[1], "x", 1); _exit(0); } reap("writer", c);
    R(pipe2(p, O_CLOEXEC | O_NONBLOCK)); R(fcntl(p[0], F_GETFD)); OK(fcntl(p[1], F_GETFL) & O_NONBLOCK);
    R(pipe((int *)8));
    // many writers: writes up to PIPE_BUF never interleave
    MUST(pipe(p));
    for (int w = 0; w < 4; w++) if (!MUST(fork())) { char m[512]; memset(m, 'A' + w, 512); for (int i = 0; i < 100; i++) wr(p[1], m, 512); _exit(0); }
    close(p[1]); int bad = 0, cnt[4] = {0};
    for (;;) { size_t h = 0; while (h < 512 && (k = read(p[0], b + h, 512 - h)) > 0) h += k; if (!h) break;
        for (int i = 1; i < 512; i++) bad += b[i] != b[0]; cnt[b[0] - 'A']++; }
    while (wait(0) > 0) {}
    out("mixed %d counts %d %d %d %d\n", bad, cnt[0], cnt[1], cnt[2], cnt[3]);
    MUST(pipe2(p, O_DIRECT)); MUST(write(p[1], "one", 3)); MUST(write(p[1], "two", 3)); R(read(p[0], b, 100)); R(read(p[0], b, 1));
    return 0;
}
