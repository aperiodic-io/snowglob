// A send that waits for room in a datagram queue and a connect that waits for a listener hold their socket: closing the
// descriptor, and giving its number to another file, changes nothing for the sleeping call. Run here and on Linux.
#include "t.h"

#define LEN (offsetof(struct sockaddr_un, sun_path) + 8)
static struct sockaddr_un name = {AF_UNIX, "\0fdsockq"};
static struct call {
    int fd;
    long r;
    int e;
} c;

static volatile int sleeper;
/* Until the thread that named itself sleeps: a fixed pause isn't enough on a loaded host. */
static void until_asleep(void) {
    char path[64], s[128];
    for (char state = 0; state != 'S';) {
        usleep(10000);
        if (!sleeper) continue;
        snprintf(path, sizeof path, "/proc/self/task/%d/stat", sleeper);
        int fd = open(path, O_RDONLY);
        long n = read(fd, s, sizeof s - 1);
        close(fd);
        if (n <= 0) continue;
        s[n] = 0;
        state = strrchr(s, ')')[2];
    }
}

static void *send_last(void *p) {
    sleeper = gettid();
    errno = 0;
    c.r = p ? send(c.fd, "last", 4, 0) : sendto(c.fd, "last", 4, 0, (void *)&name, LEN);
    c.e = errno;
    return 0;
}
static void *join_listener(void *p) {
    sleeper = gettid();
    errno = 0;
    c.r = connect(c.fd, (void *)&name, LEN);
    c.e = errno;
    return p;
}
static void result(const char *what) {
    printf("%s: %ld %s\n", what, c.r, c.r < 0 ? strerrorname_np(c.e) : "");
}
/* The number goes to a file that would take neither call. */
static void reuse(int fd) {
    close(fd);
    int n = open("/dev/null", O_RDWR);
    printf("number reused: %d\n", n == fd);
}

static void send_waits(int connected) {
    int r = socket(AF_UNIX, SOCK_DGRAM, 0), s = socket(AF_UNIX, SOCK_DGRAM, 0), n = 0;
    P(bind(r, (void *)&name, LEN));
    if (connected) P(connect(s, (void *)&name, LEN));
    while (sendto(s, "x", 1, MSG_DONTWAIT, connected ? 0 : (void *)&name, connected ? 0 : LEN) == 1) n++;
    c.fd = s;
    sleeper = 0;
    pthread_t t;
    pthread_create(&t, 0, send_last, connected ? &c : 0);
    until_asleep();
    printf("asleep: %d\n", pthread_tryjoin_np(t, 0) == EBUSY);
    reuse(s);
    char b[8];
    for (int i = 0; i < n; i++) recv(r, b, sizeof b, 0);
    pthread_join(t, 0);
    result(connected ? "connected send" : "sendto");
    long got = recv(r, b, sizeof b, MSG_DONTWAIT);
    printf("arrived: %ld %.4s\n", got, got == 4 ? b : "");
    close(r);
    close(s);
}

static void connect_waits(void) {
    int l = socket(AF_UNIX, SOCK_STREAM, 0), a = socket(AF_UNIX, SOCK_STREAM, 0), b = socket(AF_UNIX, SOCK_STREAM, 0);
    P(bind(l, (void *)&name, LEN));
    P(listen(l, 0));
    P(connect(a, (void *)&name, LEN));
    c.fd = b;
    sleeper = 0;
    pthread_t t;
    pthread_create(&t, 0, join_listener, 0);
    until_asleep();
    printf("asleep: %d\n", pthread_tryjoin_np(t, 0) == EBUSY);
    reuse(b);
    P(listen(l, 4));
    pthread_join(t, 0);
    result("connect");
    int x = accept(l, 0, 0), y = accept4(l, 0, 0, SOCK_NONBLOCK);
    char z;
    printf("second accepted: %d, reads %ld\n", y >= 0, y >= 0 ? recv(y, &z, 1, MSG_DONTWAIT) : -2);
    close(x);
    close(y);
    close(a);
    close(b);
    close(l);
}

int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    alarm(10);
    send_waits(0);
    send_waits(1);
    connect_waits();
    return 0;
}
