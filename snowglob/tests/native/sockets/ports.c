// ports: who may have, share or reach a port, in two networks and as different users. The same lines as on Linux (ports.want), run as root.
// Before this kernel had shared ports nobody could be a stranger on one; now SO_REUSEPORT would hand a part of a service's connections to whoever joins its port.
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <net/if.h>
#include <poll.h>
#include <sched.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/prctl.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <unistd.h>
static const char *e(long r) { static char b[8][32]; static int i; i = (i + 1) % 8; if (r < 0) snprintf(b[i], 32, "%s", strerrorname_np(errno)); else strcpy(b[i], "ok"); return b[i]; }
static struct sockaddr_in at(const char *ip, int p) { struct sockaddr_in a = {AF_INET, htons(p), {inet_addr(ip)}}; return a; }
static int nb(int s) { fcntl(s, F_SETFL, O_NONBLOCK); return s; }
static int opened(int t, int share) { int s = socket(AF_INET, t, 0), o = 1; if (share) setsockopt(s, 1, SO_REUSEPORT, &o, 4); return nb(s); }
static long bound(int s, int t, const char *ip, int p) { struct sockaddr_in a = at(ip, p); long r = bind(s, (void *)&a, sizeof a); return r ? r : t == SOCK_STREAM ? listen(s, 64) : 0; }
static int joined(int t, int share, const char *ip, int p, const char *who) { int s = opened(t, share); printf("  %s: %s\n", who, e(bound(s, t, ip, p))); return s; }
static void up(void) { struct ifreq r = {0}; int s = socket(AF_INET, SOCK_DGRAM, 0); strcpy(r.ifr_name, "lo"); r.ifr_flags = IFF_UP | IFF_RUNNING; if (ioctl(s, SIOCSIFFLAGS, &r)) printf("  lo: %s\n", e(-1)); close(s); }
// how many of 64 connections (or datagrams) from here come to this socket
static int come(int s, int t, const char *ip, int p) {
    int n = 0; struct sockaddr_in a = at(ip, p);
    for (int i = 0; i < 64; i++) { int c = socket(AF_INET, t, 0); if (t == SOCK_STREAM) connect(c, (void *)&a, sizeof a); else sendto(c, "x", 1, 0, (void *)&a, sizeof a); struct pollfd f = {s, POLLIN}; while (poll(&f, 1, 0) == 1) { char b[4]; int k = t == SOCK_STREAM ? accept(s, 0, 0) : recv(s, b, 4, 0); if (k < 0) break; n++; if (t == SOCK_STREAM) close(k); } close(c); }
    return n;
}
// runs f in a child, which says when it is ready and stays until it is let go
#define WITH(who, f, then) do { int h_[2], r_[2]; fflush(stdout); pipe(h_); pipe(r_); pid_t p_ = fork(); if (!p_) { prctl(PR_SET_PDEATHSIG, 9); close(h_[1]); f; fflush(stdout); write(r_[1], "x", 1); char c_; read(h_[0], &c_, 1); _exit(0); } \
    char d_; close(r_[1]); if (read(r_[0], &d_, 1) != 1) puts("  " who " ended early"); then; fflush(stdout); close(h_[1]); waitpid(p_, 0, 0); close(h_[0]); close(r_[0]); } while (0)
static void user(int u) { if (setgid(u) || setuid(u)) printf("  uid %d: %s\n", u, e(-1)); }
static void wr(const char *f, const char *t) { int d = open(f, O_WRONLY); if (d < 0 || write(d, t, strlen(t)) < 0) printf("  %s: %s\n", f, e(-1)); close(d); }
// as root of a user namespace of its own, which is user u outside
static void rooted(int u) { user(u); prctl(PR_SET_DUMPABLE, 1); if (unshare(CLONE_NEWUSER)) printf("  user namespace: %s\n", e(-1)); char m[32]; wr("/proc/self/setgroups", "deny"); snprintf(m, 32, "0 %d 1", u); wr("/proc/self/uid_map", m); wr("/proc/self/gid_map", m); if (getuid()) puts("  not 0"); }
#define NAMED(s, f) f(s, (void *)&(struct sockaddr_un){AF_UNIX, "\0ports"}, 8)
int main() {
    signal(SIGPIPE, SIG_IGN); alarm(60); int T[] = {SOCK_STREAM, SOCK_DGRAM}; const char *N[] = {"tcp", "udp"};
    for (int k = 0; k < 2; k++) {
        int t = T[k], p = 7100 + 100 * k;
        printf("%s, two users on one port\n", N[k]);
        { int s = joined(t, 1, "0.0.0.0", p, "root, shared"); joined(t, 1, "0.0.0.0", p, "root again");
          WITH("other user", user(1000); joined(t, 1, "0.0.0.0", p, "user 1000, shared"); joined(t, 1, "127.0.0.1", p, "user 1000, another address"); joined(t, 0, "0.0.0.0", p, "user 1000, alone"), ;); close(s); }
        p++;
        WITH("user 1000", user(1000); joined(t, 1, "0.0.0.0", p, "user 1000, shared"),
            joined(t, 1, "0.0.0.0", p, "root, on the port of 1000"); WITH("1001", user(1001); joined(t, 1, "0.0.0.0", p, "user 1001"), ;); WITH("1000 again", user(1000); joined(t, 1, "0.0.0.0", p, "user 1000, another process"), ;));
        p++; printf("%s, two user namespaces, one network\n", N[k]);
        WITH("root of 1000", rooted(1000); joined(t, 1, "0.0.0.0", p, "0 in one, 1000 outside"),
            WITH("root of 1001", rooted(1001); joined(t, 1, "0.0.0.0", p, "0 in another, 1001 outside"), ;);
            WITH("1000", user(1000); joined(t, 1, "0.0.0.0", p, "1000 outside"), ;); WITH("root of 1000", rooted(1000); joined(t, 1, "0.0.0.0", p, "0 in a third, 1000 outside"), ;); joined(t, 1, "0.0.0.0", p, "0 outside"));
        p++; printf("%s, two networks\n", N[k]);
        for (int share = 0; share < 2; share++, p++) {
            int s = joined(t, share, "0.0.0.0", p, share ? "first, shared" : "first");
            WITH("second", unshare(CLONE_NEWNET); up(); int o = joined(t, share, "0.0.0.0", p, share ? "second, shared" : "second"); int n = come(o, t, "127.0.0.1", p); printf("  of 64 from the second: %d there, %d in the first\n", n, come(s, t, "127.0.0.1", p)),
                printf("  of 64 from the first: %d there\n", come(s, t, "127.0.0.1", p)));
            WITH("third", unshare(CLONE_NEWNET); up(); int c = socket(AF_INET, t, 0); struct sockaddr_in a = at("127.0.0.1", p); long r = connect(c, (void *)&a, sizeof a); if (t == SOCK_DGRAM) { send(c, "x", 1, 0); usleep(10000); r = send(c, "x", 1, 0); } printf("  from a third, where nobody has it: %s\n", e(r)), ;);
            // a socket stays in the network it was made in, whoever has it
            int old = opened(t, share), c = socket(AF_INET, t, 0);
            WITH("heir", unshare(CLONE_NEWNET); up(); printf("  a socket from the first, in the second: %s\n", e(bound(old, t, "0.0.0.0", p))); struct sockaddr_in a = at("127.0.0.1", p); printf("  and one that connects: %s\n", e(connect(c, (void *)&a, sizeof a))), ;);
            close(old); close(c); close(s);
        }
        printf("%s, ports of the kernel's choice\n", N[k]); { int s = opened(t, 0); bound(s, t, "0.0.0.0", 0); struct sockaddr_in a; socklen_t l = sizeof a; getsockname(s, (void *)&a, &l); int q = ntohs(a.sin_port);
            WITH("1000", user(1000); joined(t, 1, "0.0.0.0", q, "another user on it"), ;); WITH("net", unshare(CLONE_NEWNET); up(); joined(t, 0, "0.0.0.0", q, "in another network"), ;); close(s); }
    }
    puts("names without a file, two networks"); int s = nb(socket(AF_UNIX, SOCK_STREAM, 0)); printf("  first: %s\n", e(NAMED(s, bind))); listen(s, 9);
    { int again = socket(AF_UNIX, SOCK_STREAM, 0), c = socket(AF_UNIX, SOCK_STREAM, 0), d = socket(AF_UNIX, SOCK_STREAM, 0); printf("  again: %s\n", e(NAMED(again, bind)));
      WITH("second", unshare(CLONE_NEWNET); int x = socket(AF_UNIX, SOCK_STREAM, 0); printf("  connect from the second: %s\n", e(NAMED(x, connect))); printf("  with a socket of the first: %s\n", e(NAMED(c, connect))); int o = nb(socket(AF_UNIX, SOCK_STREAM, 0));
          printf("  the same name in the second: %s\n", e(NAMED(o, bind))); listen(o, 9); printf("  now with a new socket: %s\n", e(NAMED(x, connect))); printf("  and with one of the first: %s\n", e(NAMED(d, connect))); printf("  arrived in the second: %s\n", e(accept(o, 0, 0))); printf("  and more: %s\n", e(accept(o, 0, 0))),
          printf("  arrived in the first: %s", e(accept(s, 0, 0))); printf(", %s", e(accept(s, 0, 0))); printf(", %s\n", e(accept(s, 0, 0)))); }
    return 0;
}
