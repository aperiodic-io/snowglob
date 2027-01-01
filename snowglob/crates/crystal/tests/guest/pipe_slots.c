// The room of a pipe is counted in slots of one page each, 16 unless F_SETPIPE_SZ says otherwise, and not in bytes: a pipe with
// few bytes in many slots is full, for write, poll, epoll, splice, sendfile and tee. Run here and on Linux.
#include "t.h"
#include <sys/sendfile.h>
static char big[1 << 21];
static int src, e;
static const char *why(long r) { return r < 0 ? strerrorname_np(e) : ""; }
#define R(x) ({ errno = 0; long _r = (x); e = errno; _r; })
#define SAY(x) do { long _v = R(x); printf("  %s = %ld %s\n", #x, _v, why(_v)); } while (0)
static int can(int fd, int ev) {
    struct pollfd p = {fd, ev, 0};
    return poll(&p, 1, 0) > 0 ? p.revents : 0;
}
static int held(int fd) { int n = -1; ioctl(fd, FIONREAD, &n); return n; }
static void nb(int p[2], int flags) { pipe2(p, O_NONBLOCK | flags); }
static void look(const char *what, int p[2]) {
    printf("%s: holds %d, in %d out %d\n", what, held(p[0]), can(p[0], POLLIN), can(p[1], POLLOUT));
}
// How many slots are free: a splice of one byte takes one. Destroys the state.
static int freed(int p[2]) { int n = 0; while (splice(src, &(loff_t){0}, p[1], 0, 1, SPLICE_F_NONBLOCK) == 1) n++; return n; }
static void end(const char *what, int p[2]) {
    look(what, p);
    printf("  free %d\n", freed(p));
    close(p[0]), close(p[1]);
}
static void drain(const char *what, int p[2]) {
    unsigned sum = 0;
    long n, all = 0;
    printf("%s reads:", what);
    while ((n = read(p[0], big, 5000)) > 0) {
        for (long i = 0; i < n; i++) sum = sum * 31 + (unsigned char)big[i];
        printf(" %ld", n), all += n;
    }
    printf(" all %ld sum %u\n", all, sum);
    memset(big, 'b', sizeof big);
}
static void issue(const char *what, int bytes, int splices) {
    int p[2];
    nb(p, 0);
    if (bytes) SAY(write(p[1], big, bytes));
    for (int i = 0; i < splices; i++) splice(src, &(loff_t){i}, p[1], 0, 1, 0);
    look(what, p);
    SAY(splice(src, &(loff_t){0}, p[1], 0, 1, 0));
    SAY(sendfile(p[1], src, &(off_t){0}, 1));
    SAY(splice(src, &(loff_t){0}, p[1], 0, 1, SPLICE_F_NONBLOCK));
    SAY(write(p[1], big, 1));
    SAY(write(p[1], big, 4096));
    SAY(write(p[1], big, 4097));
    SAY(write(p[1], big, 9000));
    end(what, p);
}
static void writes(void) {
    static const int sizes[][6] = {{1, 1, 1}, {4095, 1, 1}, {4095, 2, 1}, {4096, 1}, {5000, 3000, 200}, {5000, 3000, 193},
                                   {100, 5000, 3996}, {65536}, {65537, 1}, {100, 65536, 50}, {100, 70000, 3000}, {61440, 4095, 2, 1},
                                   {61440, 1, 4096, 8191, 4095}, {3000, 1096 + 4096, 1}};
    for (unsigned i = 0; i < sizeof sizes / sizeof *sizes; i++) {
        int p[2];
        nb(p, 0);
        printf("writes:");
        for (int j = 0; j < 6 && sizes[i][j]; j++) {
            long r = R(write(p[1], big, sizes[i][j]));
            printf(" %d=%ld%s", sizes[i][j], r, why(r));
        }
        printf("\n");
        end(" then", p);
    }
}
static void reads(void) {
    int p[2];
    nb(p, 0);
    for (int i = 0; i < 16; i++) write(p[1], big, 4096);
    look("16 pages", p);
    read(p[0], big, 4095);
    look("less 4095", p);
    SAY(write(p[1], big, 1));
    read(p[0], big, 1);
    look("less a page", p);
    SAY(write(p[1], big, 4096));
    SAY(write(p[1], big, 1));
    end("filled", p);
    // The front of a page that was read isn't used again.
    nb(p, 0);
    write(p[1], big, 4000), read(p[0], big, 3999);
    SAY(write(p[1], big, 97));
    end("a page read to its end but one", p);
    nb(p, 0);
    write(p[1], big, 4000), read(p[0], big, 3999);
    SAY(write(p[1], big, 96));
    end("the same, and it fits", p);
    nb(p, 0);
    write(p[1], big, 4000), read(p[0], big, 4000);
    SAY(write(p[1], big, 97));
    end("a page read", p);
}
static void packets(void) {
    int p[2];
    nb(p, O_DIRECT);
    for (int i = 0; i < 16; i++) write(p[1], "abc", 3);
    look("16 packets", p);
    SAY(write(p[1], "d", 1));
    SAY(read(p[0], big, 2));
    look("one read in part", p);
    SAY(write(p[1], "d", 1));
    fcntl(p[1], F_SETFL, O_NONBLOCK);
    SAY(read(p[0], big, 100));
    SAY(write(p[1], "plain", 5));
    SAY(write(p[1], "more", 4));
    fcntl(p[1], F_SETFL, O_NONBLOCK | O_DIRECT);
    SAY(write(p[1], "onto the plain one", 18));
    drain("packets, then plain", p);
    SAY(write(p[1], "pack", 4));
    fcntl(p[1], F_SETFL, O_NONBLOCK);
    SAY(write(p[1], "plain", 5));
    SAY(read(p[0], big, 100));
    SAY(write(p[1], "x", 1));
    SAY(read(p[0], big, 100));
    SAY(write(p[1], "plain", 5));
    fcntl(p[1], F_SETFL, O_NONBLOCK | O_DIRECT);
    SAY(write(p[1], big, 5000));
    SAY(read(p[0], big, 1000));
    SAY(read(p[0], big, 9000));
    end("packets", p);
}
static void from_file(void) {
    static const struct { long at, len; } c[] = {{0, 65536}, {100, 65536}, {100, 4000}, {4095, 2}, {0, 1 << 20}, {5, 1 << 20},
                                                 {(1 << 20) - 10, 100}, {1 << 20, 10}, {0, 0}};
    for (int how = 0; how < 2; how++)
        for (unsigned i = 0; i < sizeof c / sizeof *c; i++)
            for (int first = 0; first < 2; first++) {
                int p[2];
                nb(p, 0);
                if (first) write(p[1], big, 10);
                loff_t at = c[i].at;
                long r = R(how ? sendfile(p[1], src, &at, c[i].len) : splice(src, &at, p[1], 0, c[i].len, 0));
                printf("%s %ld+%ld behind %d: %ld %s, at %ld; ", how ? "sendfile" : "splice", c[i].at, c[i].len, first * 10, r, why(r), (long)at);
                // Into the page of a file nobody writes.
                long w = R(write(p[1], "w", 1));
                printf("write %ld %s; ", w, why(w));
                end("", p);
            }
    // Blocking: one call takes what there is room for, and doesn't wait for more.
    int p[2];
    pipe(p);
    SAY(sendfile(p[1], src, &(off_t){0}, 100000));
    close(p[0]), close(p[1]);
    pipe(p);
    SAY(splice(src, &(loff_t){7}, p[1], 0, 100000, 0));
    close(p[0]), close(p[1]);
    pipe(p);
    fcntl(p[1], F_SETPIPE_SZ, 1 << 20);
    SAY(splice(src, &(loff_t){0}, p[1], 0, 200000, 0));
    fcntl(p[0], F_SETFL, O_NONBLOCK);
    drain("what came", p);
    close(p[0]), close(p[1]);
}
static void between(int tee_) {
    static const int lens[] = {1, 3, 100, 4096, 5000, 70000};
    for (unsigned i = 0; i < 6; i++)
        for (int full = 0; full < 4; full++) {
            int a[2], b[2];
            nb(a, 0), nb(b, 0);
            write(a[1], big, 4096);
            for (int j = 0; j < 6; j++) splice(src, &(loff_t){j * 7}, a[1], 0, 3, 0);
            write(a[1], "the end", 7);
            for (int j = 0; j < full * 5 + (full == 3); j++) splice(src, &(loff_t){j}, b[1], 0, 1, 0);
            long r = R(tee_ ? tee(a[0], b[1], lens[i], 0) : splice(a[0], 0, b[1], 0, lens[i], 0));
            printf("%s %d, %d in the way: %ld %s\n", tee_ ? "tee" : "splice", lens[i], full, r, why(r));
            look(" in", a), look(" out", b);
            // Only a page that was moved whole is still written to.
            SAY(write(b[1], "x", 1));
            SAY(write(a[1], "y", 1));
            int fa = freed(a), fb = freed(b);
            printf("  free %d and %d\n", fa, fb);
            drain(" in", a), drain(" out", b);
            close(a[0]), close(a[1]), close(b[0]), close(b[1]);
        }
    int a[2], b[2];
    // Packets stay packets.
    nb(a, O_DIRECT), nb(b, 0);
    write(a[1], "abcd", 4), write(a[1], "efgh", 4), write(a[1], "ijkl", 4);
    SAY(tee_ ? tee(a[0], b[1], 6, 0) : splice(a[0], 0, b[1], 0, 6, 0));
    drain("packets in", a), drain("packets out", b);
    close(a[1]);
    // An input that ended, and an output that is full, or that nobody reads.
    SAY(tee_ ? tee(a[0], b[1], 6, 0) : splice(a[0], 0, b[1], 0, 6, 0));
    while (write(b[1], big, 4096) > 0);
    SAY(tee_ ? tee(a[0], b[1], 6, 0) : splice(a[0], 0, b[1], 0, 6, 0));
    close(b[0]);
    SAY(tee_ ? tee(a[0], b[1], 6, 0) : splice(a[0], 0, b[1], 0, 6, 0));
    close(a[0]), close(b[1]);
}
static void sizes(void) {
    int p[2];
    nb(p, 0);
    for (int i = 0; i < 5; i++) splice(src, &(loff_t){0}, p[1], 0, 1, 0);
    SAY(fcntl(p[1], F_SETPIPE_SZ, 4096));
    SAY(fcntl(p[1], F_SETPIPE_SZ, 16384));
    SAY(fcntl(p[1], F_SETPIPE_SZ, 16385));
    look("8 slots", p);
    SAY(read(p[0], big, 1));
    SAY(fcntl(p[1], F_SETPIPE_SZ, 16384));
    look("4 slots of 4", p);
    SAY(write(p[1], big, 1));
    SAY(fcntl(p[1], F_SETPIPE_SZ, 32768));
    end("8 slots again", p);
    nb(p, 0);
    SAY(fcntl(p[1], F_SETPIPE_SZ, 4096));
    SAY(write(p[1], big, 10));
    look("one slot with 10 bytes", p);
    SAY(write(p[1], big, 4086));
    SAY(write(p[1], big, 1));
    SAY(read(p[0], big, 4095));
    SAY(write(p[1], big, 1));
    SAY(read(p[0], big, 4095));
    SAY(write(p[1], big, 1));
    SAY(fcntl(p[1], F_SETPIPE_SZ, 1 << 20));
    SAY(write(p[1], big, sizeof big));
    end("a MiB", p);
}
static int news(int ep) { struct epoll_event v; return epoll_wait(ep, &v, 1, 0) > 0 ? v.events : 0; }
static void told(const char *what, int ep) { printf("%s %d\n", what, news(ep)); }
static void edges(void) {
    int p[2], q[2], ep = epoll_create1(0);
    nb(p, 0), nb(q, 0);
    struct epoll_event v = {.events = EPOLLOUT | EPOLLET};
    epoll_ctl(ep, EPOLL_CTL_ADD, p[1], &v);
    told("edges: new", ep), told("again", ep);
    for (int i = 0; i < 16; i++) splice(src, &(loff_t){0}, p[1], 0, 2, 0);
    told("full", ep);
    SAY(read(p[0], big, 1));
    told("half a slot", ep);
    SAY(read(p[0], big, 1));
    told("a slot", ep), told("again", ep);
    SAY(read(p[0], big, 2));
    told("not full before", ep);
    SAY(splice(p[0], 0, q[1], 0, 2, 0));
    told("spliced", ep);
    SAY(splice(p[0], 0, q[1], 0, 1, 0));
    told("spliced in part", ep);
    SAY(tee(p[0], q[1], 1, 0));
    told("tee", ep);
    while (write(p[1], big, 4096) > 0);
    told("full", ep);
    SAY(fcntl(p[1], F_SETPIPE_SZ, 1 << 17));
    told("grown", ep), told("again", ep);
    close(p[0]), close(p[1]), close(q[0]), close(q[1]), close(ep);
}
static struct { int fd, how; const void *b; long len, r; int e; } w;
static void *waits(void *x) {
    errno = 0;
    if (w.how == 1) w.r = splice(src, &(loff_t){0}, w.fd, 0, w.len, 0);
    else if (w.how == 2) w.r = poll(&(struct pollfd){w.fd, POLLOUT, 0}, 1, -1);
    else w.r = write(w.fd, w.b, w.len);
    w.e = errno;
    __atomic_store_n(&w.how, -1, __ATOMIC_SEQ_CST);
    return x;
}
static int done(void) {
    for (int i = 0; i < 400 && w.how >= 0; i++) usleep(5000);
    return w.how < 0;
}
// A blocked call goes on when a slot is free, and not when only bytes were read.
static void blocked(const char *what, int how, const char *b, long len, int grow) {
    int p[2];
    pipe(p);
    for (int i = 0; i < 16; i++) splice(src, &(loff_t){0}, p[1], 0, 2, 0);
    w.fd = p[1], w.how = how, w.b = b, w.len = len;
    pthread_t t;
    pthread_create(&t, 0, waits, 0);
    usleep(50000);
    int early = w.how < 0;
    if (!grow) read(p[0], big, 1);
    usleep(50000);
    printf("blocked %s: early %d, half a slot %d, ", what, early, w.how < 0);
    if (grow) fcntl(p[1], F_SETPIPE_SZ, 1 << 20);
    else read(p[0], big, 1);
    // Whoever writes more than there is a slot for needs the others, too.
    if (len > 4096 && !grow) usleep(50000), printf("one slot %d, ", w.how < 0), read(p[0], big, 30);
    int ok = done();
    if (!ok) { printf("asleep\n"); fflush(stdout); _exit(1); }
    pthread_join(t, 0);
    e = w.e;
    printf("back %ld %s, holds %d\n", w.r, why(w.r), held(p[0]));
    close(p[0]), close(p[1]);
}
static int fd_[2];
static void *many(void *x) {
    char b[700];
    memset(b, 'A' + (long)x, sizeof b);
    for (int i = 0; i < 400; i++) {
        int n = 1 + (i * 37 + (long)x * 101) % 699;
        b[n - 1] = '\n';
        if (write(fd_[1], b, n) != n) printf("short write\n");
        b[n - 1] = 'A' + (long)x;
    }
    return 0;
}
// Writes of up to PIPE_BUF bytes never mix, whatever the reader takes.
static void atomic(void) {
    pthread_t t[4];
    pipe(fd_);
    for (long i = 0; i < 4; i++) pthread_create(t + i, 0, many, (void *)i);
    long want = 0, got = 0, n, mixed = 0, lines = 0;
    for (long x = 0; x < 4; x++) for (int i = 0; i < 400; i++) want += 1 + (i * 37 + x * 101) % 699;
    char last = '\n', b[333];
    while (got < want && (n = read(fd_[0], b, sizeof b)) > 0) {
        got += n;
        for (int i = 0; i < n; i++) mixed += b[i] != '\n' && last != '\n' && b[i] != last, lines += b[i] == '\n', last = b[i];
    }
    for (int i = 0; i < 4; i++) pthread_join(t[i], 0);
    printf("atomic: %ld of %ld bytes, %ld lines, %ld mixed\n", got, want, lines, mixed);
}
// Whatever nobody thought of: the same random calls on two pipes, here and on Linux, with what each gives and leaves.
static void any(unsigned seed) {
    static const int lens[] = {1, 2, 5, 96, 97, 2048, 4000, 4095, 4096, 4097, 5000, 8192, 12289, 40000, 65536, 70000};
    int p[2][2];
    nb(p[0], 0), nb(p[1], 0);
#define RND(n) ((seed = seed * 1103515245 + 12345) >> 16) % (n)
    for (int i = 0; i < 3000; i++) {
        int op = RND(16), k = RND(2), *a = p[k], *b = p[!k];
        long len = lens[RND(16)], at = RND(20000), r;
        if (op < 4) r = R(write(a[1], big + at, len));
        else if (op < 8) r = R(read(a[0], big + (1 << 20), len));
        else if (op < 10) r = R(splice(src, &(loff_t){at}, a[1], 0, len, 0));
        else if (op < 12) r = R(splice(a[0], 0, b[1], 0, len, 0));
        else if (op < 13) r = R(tee(a[0], b[1], len, 0));
        else if (op < 14) r = R(writev(a[1], (struct iovec[]){{big, at % 300}, {big + at, len}}, 2));
        else if (op < 15) r = R(fcntl(a[1], F_SETFL, O_NONBLOCK | (at % 3 ? 0 : O_DIRECT)));
        else r = R(fcntl(a[1], F_SETPIPE_SZ, 4096 << at % 6));
        unsigned sum = 0;
        if (op >= 4 && op < 8) for (long j = 0; j < r; j++) sum = sum * 31 + (unsigned char)big[(1 << 20) + j];
        printf("any %d: %d %d %ld %ld = %ld %s %u, %d %d, %d %d\n", i, op, k, len, at, r, why(r), sum, held(a[0]), held(b[0]),
               can(a[1], POLLOUT), can(b[1], POLLOUT));
    }
    close(p[0][0]), close(p[0][1]), close(p[1][0]), close(p[1][1]);
}
int main(void) {
    setvbuf(stdout, 0, _IOFBF, 1 << 16);
    signal(SIGPIPE, SIG_IGN);
    for (int i = 0; i < 1 << 20; i++) big[i] = i * 7 + (i >> 12);
    src = memfd_create("src", 0);
    write(src, big, 1 << 20);
    issue("65535 bytes", 65535, 0);
    issue("61441 bytes", 61441, 0);
    issue("61440 bytes", 61440, 0);
    issue("16 splices of 1 byte", 0, 16);
    writes(), reads(), packets(), from_file(), between(0), between(1), sizes(), edges();
    blocked("write 1", 0, big, 1, 0), blocked("write 4096", 0, big, 4096, 0), blocked("write 20000", 0, big, 20000, 0);
    blocked("splice", 1, 0, 9000, 0), blocked("poll", 2, 0, 0, 0);
    blocked("write 20000, grown", 0, big, 20000, 1), blocked("splice, grown", 1, 0, 9000, 1), blocked("poll, grown", 2, 0, 0, 1);
    atomic();
    for (int i = 0; i < 1 << 20; i++) big[i] = i * 7 + (i >> 12);
    any(1), any(2), any(3), any(4);
    return 0;
}
