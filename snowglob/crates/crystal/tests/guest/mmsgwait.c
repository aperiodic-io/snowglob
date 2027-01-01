/* sendmmsg and recvmmsg when a message has to wait: each message of the call is a call of its own, as on Linux. Every
 * message that is reported sent arrives, with its bytes and the file it passes; one that is not reported does not arrive. */
#include "t.h"

#define BIG (1 << 21)
static char big[BIG];
static pthread_t writer;

static void on_usr1(int s) { (void)s; }

static void rcvtimeo(int fd, int ms) {
    struct timeval tv = {.tv_sec = ms / 1000, .tv_usec = ms % 1000 * 1000};
    setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof tv);
}

/* Fill the sending side until it takes no more; how much that is differs between kernels and is not printed. */
static long fill(int fd, int one) {
    long n = 0;
    char b[4096] = {0};
    for (;;) {
        long r = send(fd, b, one ? 1 : sizeof b, MSG_DONTWAIT);
        if (r < 0) {
            return errno == EAGAIN ? n : -errno;
        }
        n += one ? 1 : r;
    }
}

/* A datagram socket connected to one that is not connected back: it waits for room in that one's queue, which each message
 * that is read makes for one more. s[0] sends, s[1] receives. */
static void queue_pair(int s[2]) {
    static int n;
    struct sockaddr_un a = {.sun_family = AF_UNIX};
    int len = offsetof(struct sockaddr_un, sun_path) + 1 + sprintf(a.sun_path + 1, "mmsgwait-%d-%d", getpid(), n++);
    s[1] = socket(AF_UNIX, SOCK_DGRAM, 0);
    s[0] = socket(AF_UNIX, SOCK_DGRAM, 0);
    if (bind(s[1], (struct sockaddr *)&a, len) < 0 || connect(s[0], (struct sockaddr *)&a, len) < 0) {
        printf("queue_pair: %s\n", strerrorname_np(errno));
    }
}

struct msgs {
    struct mmsghdr m[3];
    struct iovec iov[3];
    union {
        struct cmsghdr h;
        char b[CMSG_SPACE(sizeof(int))];
    } c;
};

/* Three messages; the second passes `fd`. */
static void three(struct msgs *s, const char *a, long alen, const char *b, const char *c, int fd) {
    memset(s, 0, sizeof *s);
    const char *d[3] = {a, b, c};
    long l[3] = {alen, (long)strlen(b), (long)strlen(c)};
    for (int i = 0; i < 3; i++) {
        s->iov[i].iov_base = (void *)d[i];
        s->iov[i].iov_len = l[i];
        s->m[i].msg_hdr.msg_iov = &s->iov[i];
        s->m[i].msg_hdr.msg_iovlen = 1;
        s->m[i].msg_len = 4000000000u; /* what no answer can be */
    }
    if (fd >= 0) {
        s->m[1].msg_hdr.msg_control = s->c.b;
        s->m[1].msg_hdr.msg_controllen = sizeof s->c.b;
        struct cmsghdr *h = CMSG_FIRSTHDR(&s->m[1].msg_hdr);
        h->cmsg_level = SOL_SOCKET;
        h->cmsg_type = SCM_RIGHTS;
        h->cmsg_len = CMSG_LEN(sizeof(int));
        memcpy(CMSG_DATA(h), &fd, sizeof fd);
    }
}

/* A pipe whose read end is passed; it holds one byte to show that the passed file is the right one. */
static int passed_pipe(int p[2]) {
    if (pipe(p) < 0 || write(p[1], "P", 1) != 1) {
        return -1;
    }
    return p[0];
}

/* Receive one message of at most `len` bytes and say what came: the bytes, and whether a file came and what it reads. */
static void take(const char *who, int fd, long len, int flags) {
    char b[64] = {0};
    union {
        struct cmsghdr h;
        char b[CMSG_SPACE(4 * sizeof(int))];
    } c;
    struct iovec iov = {b, len};
    struct msghdr m = {.msg_iov = &iov, .msg_iovlen = 1, .msg_control = c.b, .msg_controllen = sizeof c.b};
    errno = 0;
    long r = recvmsg(fd, &m, flags);
    if (r < 0) {
        printf("%s: recvmsg = -1 %s\n", who, strerrorname_np(errno));
        return;
    }
    char what = '-';
    int files = 0;
    for (struct cmsghdr *h = CMSG_FIRSTHDR(&m); h; h = CMSG_NXTHDR(&m, h)) {
        if (h->cmsg_level == SOL_SOCKET && h->cmsg_type == SCM_RIGHTS) {
            int n = (h->cmsg_len - CMSG_LEN(0)) / sizeof(int);
            for (int i = 0; i < n; i++) {
                int f;
                memcpy(&f, CMSG_DATA(h) + i * sizeof(int), sizeof f);
                files++;
                if (read(f, &what, 1) != 1) {
                    what = '?';
                }
                close(f);
            }
        }
    }
    printf("%s: %ld '%.*s' files %d reads %c flags %#x\n", who, r, (int)r, b, files, what, m.msg_flags);
}

/* Read exactly `n` bytes of a stream and check that they are all `c` (0 for the filling). */
static void skip(const char *who, int fd, long n, char c) {
    static char b[65536];
    long got = 0, wrong = 0;
    while (got < n) {
        long want = n - got < (long)sizeof b ? n - got : (long)sizeof b;
        long r = read(fd, b, want);
        if (r <= 0) {
            printf("%s: read = %ld %s after %ld of %s\n", who, r, r < 0 ? strerrorname_np(errno) : "", got, c ? "the first message" : "the filling");
            return;
        }
        for (long i = 0; i < r; i++) {
            wrong += b[i] != c;
        }
        got += r;
    }
    printf("%s: %s read whole, %ld wrong\n", who, c ? "first message" : "filling", wrong);
}

static void said(const char *who, long r, struct msgs *s, long first) {
    int e = errno;
    printf("%s: sendmmsg = %ld %s lens", who, r, r < 0 ? strerrorname_np(e) : "");
    for (int i = 0; i < 3; i++) {
        long l = s->m[i].msg_len;
        if (i == 0 && first > 0 && l > 0 && l < first) {
            printf(" part");
        } else {
            printf(" %ld", l);
        }
    }
    printf("\n");
}

/* 1. A full stream, a first message bigger than the buffer, a reader that comes late. */
struct late_stream {
    int fd;
    long filled;
};
static void *late_stream_reader(void *p) {
    struct late_stream *a = p;
    usleep(100000);
    skip("stream", a->fd, a->filled, 0);
    skip("stream", a->fd, BIG, 'A');
    take("stream second", a->fd, 3, 0);
    take("stream third", a->fd, 3, 0);
    take("stream nothing more", a->fd, 3, MSG_DONTWAIT);
    return 0;
}
static void full_stream(void) {
    int s[2], p[2];
    socketpair(AF_UNIX, SOCK_STREAM, 0, s);
    rcvtimeo(s[1], 3000);
    struct late_stream a = {.fd = s[1], .filled = fill(s[0], 0)};
    struct msgs m;
    three(&m, big, BIG, "BBB", "CCC", passed_pipe(p));
    pthread_t t;
    pthread_create(&t, 0, late_stream_reader, &a);
    errno = 0;
    long r = sendmmsg(s[0], m.m, 3, 0);
    int e = errno;
    pthread_join(t, 0);
    errno = e;
    said("stream", r, &m, 0);
    close(p[0]), close(p[1]), close(s[0]), close(s[1]);
}

/* 2. A full queue; the reader takes one message now and then, so that every message of the call waits. */
struct late_dgram {
    int fd;
    long filled;
};
static void *late_dgram_reader(void *p) {
    struct late_dgram *a = p;
    char b;
    for (int i = 0; i < 3; i++) {
        usleep(50000);
        recv(a->fd, &b, 1, 0);
    }
    long wrong = 0;
    for (long i = 3; i < a->filled; i++) {
        wrong += recv(a->fd, &b, 1, 0) != 1;
    }
    printf("dgram: filling read, %ld wrong\n", wrong);
    take("dgram first", a->fd, 8, 0);
    take("dgram second", a->fd, 8, 0);
    take("dgram third", a->fd, 8, 0);
    take("dgram nothing more", a->fd, 8, MSG_DONTWAIT);
    return 0;
}
static void full_dgram(const char *who) {
    int s[2], p[2];
    queue_pair(s);
    rcvtimeo(s[1], 3000);
    struct late_dgram a = {.fd = s[1], .filled = fill(s[0], 1)};
    struct msgs m;
    three(&m, "AAA", 3, "BBB", "CCC", passed_pipe(p));
    pthread_t t;
    pthread_create(&t, 0, late_dgram_reader, &a);
    errno = 0;
    long r = sendmmsg(s[0], m.m, 3, 0);
    int e = errno;
    pthread_join(t, 0);
    errno = e;
    said(who, r, &m, 0);
    close(p[0]), close(p[1]), close(s[0]), close(s[1]);
}

/* 3. A time limit ends the first message after a part: the call reports that part, and the second message is not sent. */
static void part_then_time(void) {
    int s[2], p[2];
    socketpair(AF_UNIX, SOCK_STREAM, 0, s);
    struct timeval tv = {0, 100000};
    setsockopt(s[0], SOL_SOCKET, SO_SNDTIMEO, &tv, sizeof tv);
    struct msgs m;
    three(&m, big, BIG, "BBB", "CCC", passed_pipe(p));
    errno = 0;
    long r = sendmmsg(s[0], m.m, 3, 0);
    said("time", r, &m, BIG);
    long all = 0, n;
    static char b[65536];
    while ((n = recv(s[1], b, sizeof b, MSG_DONTWAIT)) > 0) {
        all += n;
    }
    printf("time: %s arrived\n", all == m.m[0].msg_len ? "what was reported" : "something else");
    close(p[0]), close(p[1]), close(s[0]), close(s[1]);
}

/* 4. A signal while a later message waits: the call reports the messages before, and does not begin again. */
struct poke {
    int fd;
    int reads;
};
static void *poke_reader(void *p) {
    struct poke *a = p;
    char b;
    usleep(100000);
    for (int i = 0; i < a->reads; i++) {
        recv(a->fd, &b, 1, 0);
    }
    usleep(200000);
    pthread_kill(writer, SIGUSR1);
    return 0;
}
static void signal_while_waiting(int restart, int stream) {
    const char *who = stream ? (restart ? "signal stream restart" : "signal stream") : (restart ? "signal dgram restart" : "signal dgram");
    struct sigaction sa = {.sa_handler = on_usr1, .sa_flags = restart ? SA_RESTART : 0};
    sigaction(SIGUSR1, &sa, 0);
    int s[2], p[2];
    if (stream) {
        socketpair(AF_UNIX, SOCK_STREAM, 0, s);
    } else {
        queue_pair(s);
    }
    long filled = stream ? 0 : fill(s[0], 1);
    struct msgs m;
    if (stream) {
        three(&m, big, BIG, "BBB", "CCC", passed_pipe(p));
    } else {
        three(&m, "A", 1, "B", "C", passed_pipe(p));
    }
    struct poke a = {.fd = s[1], .reads = stream ? 0 : 1};
    writer = pthread_self();
    pthread_t t;
    pthread_create(&t, 0, poke_reader, &a);
    errno = 0;
    long r = sendmmsg(s[0], m.m, 3, 0);
    said(who, r, &m, stream ? BIG : 0);
    pthread_join(t, 0);
    long all = 0, n, files = 0;
    static char b[65536];
    char seen[8] = {0};
    int k = 0;
    for (;;) {
        union {
            struct cmsghdr h;
            char b[CMSG_SPACE(sizeof(int))];
        } c;
        struct iovec iov = {b, sizeof b};
        struct msghdr h = {.msg_iov = &iov, .msg_iovlen = 1, .msg_control = c.b, .msg_controllen = sizeof c.b};
        if ((n = recvmsg(s[1], &h, MSG_DONTWAIT)) <= 0) {
            break;
        }
        if (h.msg_controllen > 0) {
            int f;
            memcpy(&f, CMSG_DATA(CMSG_FIRSTHDR(&h)), sizeof f);
            close(f);
            files++;
        }
        if (!stream && n == 1 && b[0] != 0 && k < 7) {
            seen[k++] = b[0];
        }
        all += n;
    }
    if (stream) {
        printf("%s: %s arrived, files %ld\n", who, all == m.m[0].msg_len ? "what was reported" : "something else", files);
    } else {
        printf("%s: filling %s, then '%s', files %ld\n", who, all - k == filled - 1 ? "whole" : "not whole", seen, files);
    }
    close(p[0]), close(p[1]), close(s[0]), close(s[1]);
    signal(SIGUSR1, SIG_DFL);
}

/* 5. The second message can't be read: the first is reported, and nothing after it is sent. */
static void bad_second(void) {
    int s[2], p[2];
    socketpair(AF_UNIX, SOCK_DGRAM, 0, s);
    struct msgs m;
    three(&m, "AAA", 3, "BBB", "CCC", passed_pipe(p));
    m.iov[1].iov_base = (void *)8;
    errno = 0;
    long r = sendmmsg(s[0], m.m, 3, 0);
    said("fault", r, &m, 0);
    take("fault first", s[1], 8, MSG_DONTWAIT);
    take("fault nothing more", s[1], 8, MSG_DONTWAIT);
    close(p[0]), close(p[1]), close(s[0]), close(s[1]);
}

/* 6. recvmmsg with MSG_WAITALL on a stream: the first message waits for the rest of its bytes; the second begins afresh. */
static int late_fd;
static void *late_writer(void *p) {
    (void)p;
    usleep(100000);
    write(late_fd, "ab", 2);
    usleep(100000);
    write(late_fd, "cdefgh", 6);
    return 0;
}
static void recv_waitall(void) {
    int s[2];
    socketpair(AF_UNIX, SOCK_STREAM, 0, s);
    late_fd = s[0];
    char b[2][5] = {{0}};
    struct iovec iov[2] = {{b[0], 4}, {b[1], 4}};
    struct mmsghdr m[2] = {0};
    for (int i = 0; i < 2; i++) {
        m[i].msg_hdr.msg_iov = &iov[i];
        m[i].msg_hdr.msg_iovlen = 1;
    }
    pthread_t t;
    pthread_create(&t, 0, late_writer, 0);
    errno = 0;
    long r = recvmmsg(s[1], m, 2, MSG_WAITALL, 0);
    printf("waitall: recvmmsg = %ld %s lens %u '%s' %u '%s'\n", r, r < 0 ? strerrorname_np(errno) : "", m[0].msg_len, b[0], m[1].msg_len, b[1]);
    pthread_join(t, 0);
    char c;
    printf("waitall: nothing more: %ld\n", recv(s[1], &c, 1, MSG_DONTWAIT));
    close(s[0]), close(s[1]);
}

/* 7. recvmmsg of three messages where the second passes a file. */
static void recv_three(void) {
    int s[2], p[2];
    socketpair(AF_UNIX, SOCK_SEQPACKET, 0, s);
    struct msgs m;
    three(&m, "AAA", 3, "BBB", "CCC", passed_pipe(p));
    errno = 0;
    long r = sendmmsg(s[0], m.m, 3, 0);
    said("recvmmsg", r, &m, 0);
    char b[3][9] = {{0}};
    union {
        struct cmsghdr h;
        char b[CMSG_SPACE(sizeof(int))];
    } c[3];
    struct iovec iov[3];
    struct mmsghdr h[3] = {0};
    for (int i = 0; i < 3; i++) {
        iov[i] = (struct iovec){b[i], 8};
        h[i].msg_hdr.msg_iov = &iov[i];
        h[i].msg_hdr.msg_iovlen = 1;
        h[i].msg_hdr.msg_control = c[i].b;
        h[i].msg_hdr.msg_controllen = sizeof c[i].b;
    }
    errno = 0;
    r = recvmmsg(s[1], h, 3, 0, 0);
    printf("recvmmsg: = %ld %s", r, r < 0 ? strerrorname_np(errno) : "");
    for (int i = 0; i < 3 && i < r; i++) {
        char what = '-';
        if (h[i].msg_hdr.msg_controllen > 0) {
            int f;
            memcpy(&f, CMSG_DATA(CMSG_FIRSTHDR(&h[i].msg_hdr)), sizeof f);
            if (read(f, &what, 1) != 1) {
                what = '?';
            }
            close(f);
        }
        printf(" %u '%s' reads %c", h[i].msg_len, b[i], what);
    }
    printf("\n");
    close(p[0]), close(p[1]), close(s[0]), close(s[1]);
}

int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    alarm(30);
    memset(big, 'A', sizeof big);
    full_stream();
    full_dgram("dgram");
    part_then_time();
    signal_while_waiting(1, 0);
    signal_while_waiting(0, 0);
    signal_while_waiting(1, 1);
    signal_while_waiting(0, 1);
    bad_second();
    recv_waitall();
    recv_three();
    return 0;
}
