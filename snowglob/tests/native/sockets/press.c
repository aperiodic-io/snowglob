// press: one process has filled all queues it can get (flood's way), and others go on: a pipe, streams, datagrams. Slower, or told so, but nothing is lost silently, nobody waits for ever, and
// nobody who asks poll() first is sent round in circles. When the hog is gone all is as before.
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <unistd.h>
static unsigned char b[100000]; static int bad;
static void ok(int c, const char *n, const char *w, long x) { printf("%s %s: %s %ld\n", c ? "ok  " : "FAIL", n, w, x); bad |= !c; }
static int tcp(int *q) { int l = socket(2, 1, 0); struct sockaddr_in a = {AF_INET, 0, {htonl(INADDR_LOOPBACK)}}; socklen_t n = sizeof a; bind(l, (void *)&a, n); listen(l, 5); getsockname(l, (void *)&a, &n); q[1] = socket(2, 1, 0); int r = connect(q[1], (void *)&a, n); q[0] = accept(l, 0, 0); close(l); return r; }
// 3 MB from one process to another, the sender asks poll first
static void stream(const char *n, int r, int w) {
    long want = 3 << 20, got = 0, rounds = 0, idle = 0; fcntl(w, F_SETFL, O_NONBLOCK); fflush(stdout);
    pid_t p = fork(); if (!p) { close(r); for (long at = 0; at < want;) { struct pollfd f = {w, POLLOUT}; poll(&f, 1, -1); rounds++; for (int i = 0; i < 9000; i++) b[i] = (at + i) * 7 >> 3; long k = write(w, b, want - at < 9000 ? want - at : 9000); if (k > 0) at += k; else if (errno == EAGAIN) idle++; else _exit(3); } _exit(idle > 3000 ? 4 : 0); }
    close(w); int wrong = 0; for (long k; (k = read(r, b, 5000)) > 0; got += k) for (int i = 0; i < k; i++) wrong |= b[i] != (unsigned char)((got + i) * 7 >> 3);
    int st; waitpid(p, &st, 0); close(r); ok(got == want && !wrong && !st, n, wrong ? "WRONG bytes" : WEXITSTATUS(st) == 4 ? "poll sends in circles" : "bytes", got);
}
static void all(const char *when) {
    int q[2]; printf("%s\n", when);
    if (pipe(q)) ok(0, "pipe", strerrorname_np(errno), 0); else stream("pipe", q[0], q[1]);
    if (socketpair(1, SOCK_STREAM, 0, q)) ok(0, "unix stream", strerrorname_np(errno), 0); else stream("unix stream", q[0], q[1]);
    if (tcp(q)) ok(0, "tcp", strerrorname_np(errno), 0); else stream("tcp", q[0], q[1]);
    for (int k = 0; k < 2; k++) {
        if (k == 0) socketpair(1, SOCK_DGRAM, 0, q); else { struct sockaddr_in a = {AF_INET, 0, {htonl(INADDR_LOOPBACK)}}; socklen_t l = sizeof a; q[0] = socket(2, 2, 0); q[1] = socket(2, 2, 0); bind(q[0], (void *)&a, l); getsockname(q[0], (void *)&a, &l); connect(q[1], (void *)&a, l); }
        int n = 0; for (int i = 0; i < 500; i++) { memset(b, i, 900); if (send(q[1], b, 900, 0) != 900) break; if (recv(q[0], b, sizeof b, MSG_DONTWAIT) == 900 && b[899] == (unsigned char)i) n++; } ok(n == 500, k ? "udp" : "unix datagrams", "of 500 there and right", n); close(q[0]); close(q[1]);
    }
}
int main() {
    signal(SIGPIPE, SIG_IGN); struct rlimit r = {1 << 20, 1 << 20}; setrlimit(RLIMIT_NOFILE, &r); all("alone"); int go[2]; pipe(go); fflush(stdout); pid_t p[3]; char c; long said = 0;
    for (int i = 0; i < 3; i++) if (!(p[i] = fork())) {
        int n = 0, m = 0, e = 0, q[2]; for (; n < 1200 && !socketpair(1, i ? SOCK_STREAM : SOCK_DGRAM, 0, q); n++) { fcntl(q[0], F_SETFL, O_NONBLOCK); long k; while ((k = send(q[0], b, i ? 65536 : 60000, 0)) > 0) m += k >> 10; if (errno != EAGAIN) e = errno; }
        printf("hog: %d pairs, %d KB, %s\n", n, m, e ? strerrorname_np(e) : "no error"); fflush(stdout); write(go[1], "x", 1); pause();
    }
    for (int i = 0; i < 3; i++) read(go[0], &c, 1); all("beside a hog"); for (int i = 0; i < 3; i++) { kill(p[i], 9); waitpid(p[i], 0, 0); } all("after it");
    puts(bad ? "FAIL" : "ok all went on"); (void)said; return bad;
}
