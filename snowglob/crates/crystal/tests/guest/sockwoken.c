// A thread waits in a socket call and another signals it, but only once it sleeps in that call: what /proc says of it after it said
// that it is about to call. A signal that comes earlier runs its handler before the call, which then waits for ever, on Linux too.
// So whoever hangs here has lost a wakeup. Each round prints one line.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/syscall.h>
#include <unistd.h>
static int fd, peer, kind;
static volatile int tid, calls, ran;
static void on(int s) { ran++; }
static void *waits(void *p) {
    char b[8], text[64];
    struct iovec v = {b, 8};
    struct msghdr h = {.msg_iov = &v, .msg_iovlen = 1};
    struct mmsghdr m = {.msg_hdr = h};
    tid = syscall(SYS_gettid);
    __sync_synchronize();
    calls = 1;
    long r = kind == 0   ? recvmsg(fd, &h, 0)
             : kind == 1 ? recvfrom(fd, b, 8, 0, 0, 0)
             : kind == 2 ? recvmmsg(fd, &m, 1, 0, 0)
                         : accept(fd, 0, 0);
    int e = errno;
    write(1, text, sprintf(text, "%d: %ld %s, handler %d\n", kind, r < 0 ? r : 1, r < 0 ? strerror(e) : "-", ran));
    return 0;
}
static char state(int t) {
    char path[64], b[256];
    sprintf(path, "/proc/self/task/%d/stat", t);
    int f = open(path, O_RDONLY), n = read(f, b, 255);
    close(f);
    b[n < 0 ? 0 : n] = 0;
    char *at = strrchr(b, ')');
    return at ? at[2] : '?';
}
int main(int c, char **argv) {
    // The last rounds have SA_RESTART: the call goes on after the handler, until something comes.
    for (int round = 0; round < 24; round++) {
        int again = round >= 16, sv[2];
        kind = again ? round % 3 : round % 4;
        struct sigaction a = {.sa_handler = on, .sa_flags = again ? SA_RESTART : 0};
        sigaction(SIGUSR1, &a, 0);
        if (kind == 3) {
            struct sockaddr_in in = {.sin_family = AF_INET, .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
            fd = socket(AF_INET, SOCK_STREAM, 0), peer = -1;
            bind(fd, (void *)&in, sizeof in);
            listen(fd, 1);
        } else {
            socketpair(AF_UNIX, round & 4 ? SOCK_STREAM : SOCK_DGRAM, 0, sv);
            fd = sv[0], peer = sv[1];
        }
        calls = ran = 0;
        pthread_t t;
        pthread_create(&t, 0, waits, 0);
        while (!calls || state(tid) != 'S')
            usleep(50);
        usleep(round * 37);
        pthread_kill(t, SIGUSR1);
        if (again) {
            while (!ran || state(tid) != 'S')
                usleep(50);
            write(peer, "x", 1);
        }
        pthread_join(t, 0);
        close(fd);
        if (peer >= 0)
            close(peer);
    }
    return 0;
}
