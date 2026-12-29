// sock [NAME...]: what programs rely on, one small scene each; prints the same natively and in snowglob (sock.want is what Linux 6.18 said).
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <linux/errqueue.h>
#include <linux/filter.h>
#include <netinet/tcp.h>
#include <netinet/udp.h>
#include <poll.h>
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
static const char *en(void) { return strerrorname_np(errno); }
static const char *rc(long r) { static char b[8][32]; static int i; i = (i + 1) % 8; if (r < 0) return en(); sprintf(b[i], "%ld", r); return b[i]; }
static struct sockaddr_in in(const char *ip, int port) { struct sockaddr_in a = {AF_INET, htons(port)}; a.sin_addr.s_addr = inet_addr(ip); return a; }
static int opt(int s, int l, int o, int v) { return setsockopt(s, l, o, &v, 4); }
static int mk(int ty, const char *ip, int port) { int s = socket(AF_INET, ty, 0); struct sockaddr_in a = in(ip, port); return bind(s, (void *)&a, sizeof a) ? -1 : s; }
static int portof(int s) { struct sockaddr_in a; socklen_t l = sizeof a; getsockname(s, (void *)&a, &l); return ntohs(a.sin_port); }
static int bnd(int s, const char *ip, int port) { struct sockaddr_in a = in(ip, port); return bind(s, (void *)&a, sizeof a); }
static int con(int s, const char *ip, int port) { struct sockaddr_in a = in(ip, port); return connect(s, (void *)&a, sizeof a); }
static int to(int s, const char *ip, int port, int n) { static char b[70000]; struct sockaddr_in a = in(ip, port); return sendto(s, b, n, 0, (void *)&a, sizeof a); }
static int as(int uid, int (*f)(int), int x) { int p = fork(), st; if (!p) { if (uid) setresuid(uid, uid, uid); int r = f(x); _exit(r < 0 ? errno : 0); } waitpid(p, &st, 0); return WEXITSTATUS(st); }

// SO_REUSEPORT: several listeners on one port, as Kong, nginx, HAProxy and Envoy open them.
static int rp(int ty, int port, int ip, int lis) { int s = socket(AF_INET, ty, 0); opt(s, 1, SO_REUSEPORT, 1); if (bnd(s, ip ? "0.0.0.0" : "127.0.0.1", port)) return -1; return lis ? listen(s, 64) ? -1 : s : s; }
static int other(int port) { return rp(SOCK_STREAM, port, 0, 1); }
static int otheru(int port) { return rp(SOCK_DGRAM, port, 0, 0); }
static void reuseport(void) {
    for (int ty = 1; ty < 3; ty++) {
        int l[4], n[4] = {0}, p; l[0] = rp(ty, 0, 0, ty == 1); p = portof(l[0]); for (int i = 1; i < 4; i++) l[i] = rp(ty, p, 0, ty == 1);
        printf("%s: four on one port %s\n", ty == 1 ? "tcp" : "udp", l[3] >= 0 ? "ok" : en()); int c[400];
        for (int i = 0; i < 400; i++) { c[i] = socket(AF_INET, ty, 0); if (ty == 1) con(c[i], "127.0.0.1", p); else to(c[i], "127.0.0.1", p, 1); if (ty == 1 && i % 50 == 49) for (int k = 0; k < 4; k++) { int f; while ((f = accept4(l[k], 0, 0, SOCK_NONBLOCK)) >= 0 || errno != EAGAIN) { if (f < 0) break; n[k]++; close(f); struct pollfd q = {l[k], POLLIN}; if (!poll(&q, 1, 0)) break; } } }
        char b[9]; if (ty == 2) for (int k = 0; k < 4; k++) while (recv(l[k], b, 9, MSG_DONTWAIT) == 1) n[k]++;
        int all = n[0] + n[1] + n[2] + n[3], ok = 1; for (int k = 0; k < 4; k++) ok &= n[k] > 40; printf("  served %d, %s\n", all, ok ? "spread among all" : "NOT SPREAD"); if (!ok) printf("  # %d %d %d %d\n", n[0], n[1], n[2], n[3]);
        printf("  one partner always meets the same one: "); if (ty == 2) { for (int i = 0; i < 20; i++) to(c[0], "127.0.0.1", p, 1); int hit = 0; for (int k = 0; k < 4; k++) { int m = 0; while (recv(l[k], b, 9, MSG_DONTWAIT) == 1) m++; hit += m == 20; } printf("%d\n", hit); } else printf("-\n");
        printf("  another user: %s\n", strerrorname_np(as(1000, ty == 1 ? other : otheru, p)) ?: "ok"); printf("  the same user, another process: %d\n", as(0, ty == 1 ? other : otheru, p));
        int s = socket(AF_INET, ty, 0); printf("  without the option: %s\n", rc(bnd(s, "127.0.0.1", p))); close(s); s = socket(AF_INET, ty, 0); opt(s, 1, SO_REUSEPORT, 1); printf("  with it, every address: %s\n", rc(bnd(s, "0.0.0.0", p))); close(s);
        close(l[0]); close(l[1]); close(l[2]); int m = 0; for (int i = 0; i < 20; i++) { int q = socket(AF_INET, ty, 0); if (ty == 1) { m += !con(q, "127.0.0.1", p); int f = accept(l[3], 0, 0); close(f); } else { to(q, "127.0.0.1", p, 1); m += recv(l[3], b, 9, MSG_DONTWAIT) == 1; } close(q); } printf("  the last one alone serves %d of 20\n", m); close(l[3]); for (int i = 0; i < 400; i++) close(c[i]);
    }
    int a = socket(AF_INET, 1, 0), b = socket(AF_INET, 1, 0); opt(a, 1, SO_REUSEADDR, 1); opt(b, 1, SO_REUSEADDR, 1); bnd(a, "127.0.0.1", 7001); printf("SO_REUSEADDR: bind %s", rc(bnd(b, "127.0.0.1", 7001))); printf(", listen %s", rc(listen(a, 1))); printf(", the second %s\n", rc(listen(b, 1)));
    int x = socket(AF_INET, 1, 0), y; opt(x, 1, SO_REUSEPORT, 1); bnd(x, "127.0.0.1", 7002); y = socket(AF_INET, 1, 0); bnd(y, "127.0.0.1", 7002); opt(y, 1, SO_REUSEPORT, 1); printf("given after a bind that failed: %s\n", rc(bnd(y, "127.0.0.1", 7002)));
    int l = mk(1, "127.0.0.1", 7003); listen(l, 5); int c = socket(AF_INET, 1, 0); con(c, "127.0.0.1", 7003); int d = accept(l, 0, 0); close(l); int z = socket(AF_INET, 1, 0); printf("a port with a connection, listener gone: %s", rc(bnd(z, "127.0.0.1", 7003))); opt(z, 1, SO_REUSEADDR, 1); printf(", with SO_REUSEADDR %s\n", rc(bnd(z, "127.0.0.1", 7003))); opt(d, 1, SO_REUSEADDR, 1); printf("and on the connection too: %s\n", rc(bnd(z, "127.0.0.1", 7003)));
    int u = mk(2, "0.0.0.0", 7004), v = mk(2, "127.0.0.1", 7004); printf("udp, every address and one: %s\n", v < 0 ? en() : "ok");
    int m = socket(AF_INET, 2, 0), k = socket(AF_INET, 2, 0); opt(m, 1, SO_REUSEADDR, 1); opt(k, 1, SO_REUSEADDR, 1); bnd(m, "0.0.0.0", 7005); bnd(k, "127.0.0.1", 7005); to(u, "127.0.0.1", 7005, 5); char w[9]; printf("the more exact one gets it: %s", rc(recv(k, w, 9, MSG_DONTWAIT))); printf(" %s\n", rc(recv(m, w, 9, MSG_DONTWAIT)));
}

// A datagram's way: where answers come from, IP_PKTINFO in both directions, TTL and TOS. Caddy's HTTP/3, DNS servers and WireGuard rely on it.
static const char *dg(int s) { // one datagram: length, sender, control messages
    static char o[600]; char b[300], c[400]; struct sockaddr_in f = {0}; struct iovec v = {b, 300}; struct msghdr m = {&f, sizeof f, &v, 1, c, sizeof c}; long r = recvmsg(s, &m, MSG_DONTWAIT); if (r < 0) return en();
    char *p = o + sprintf(o, "%ld from %s f%x", r, inet_ntoa(f.sin_addr), m.msg_flags);
    for (struct cmsghdr *h = CMSG_FIRSTHDR(&m); h; h = CMSG_NXTHDR(&m, h)) { unsigned char *d = CMSG_DATA(h); p += sprintf(p, " [%d %d %d:", h->cmsg_level, h->cmsg_type, (int)(h->cmsg_len - CMSG_LEN(0)));
        if (h->cmsg_level == 0 && h->cmsg_type == IP_PKTINFO) { struct in_pktinfo *i = (void *)d; p += sprintf(p, " if%d %s", i->ipi_ifindex, inet_ntoa(i->ipi_spec_dst)); p += sprintf(p, " %s", inet_ntoa(i->ipi_addr)); }
        else if (h->cmsg_level == 0 && h->cmsg_type == IP_ORIGDSTADDR) p += sprintf(p, " %s", inet_ntoa(((struct sockaddr_in *)d)->sin_addr)); else p += sprintf(p, " %d", h->cmsg_len < 20 ? *d : *(int *)d); p += sprintf(p, "]"); }
    return o;
}
static int cm(int s, const char *ip, int port, int lv, int ty, const void *d, int n) { char c[200] = {0}; struct sockaddr_in a = in(ip, port); struct iovec v = {"hello", 5}; struct msghdr m = {ip ? &a : 0, ip ? sizeof a : 0, &v, 1, c, CMSG_SPACE(n)}; struct cmsghdr *h = CMSG_FIRSTHDR(&m); h->cmsg_level = lv; h->cmsg_type = ty; h->cmsg_len = CMSG_LEN(n); memcpy(CMSG_DATA(h), d, n); return sendmsg(s, &m, 0); }
static int pi(int s, const char *ip, int port, const char *src, int nr) { struct in_pktinfo i = {nr}; i.ipi_spec_dst.s_addr = inet_addr(src); return cm(s, ip, port, 0, IP_PKTINFO, &i, sizeof i); }
static void way(void) {
    static const char *ip[] = {"127.0.0.1", "127.0.0.2", "10.0.2.15", "0.0.0.0"}; int a = mk(2, "0.0.0.0", 7100), c = mk(2, "0.0.0.0", 7101), t = 77; char b[99];
    for (int i = 0; i < 4; i++) { to(c, ip[i], 7100, 3); struct sockaddr_in f; socklen_t l = sizeof f; recvfrom(a, b, 9, 0, (void *)&f, &l); printf("sent to %s: from %s", ip[i], inet_ntoa(f.sin_addr)); sendto(a, "ab", 2, 0, (void *)&f, l); printf(", answered %s\n", dg(c)); }
    opt(a, 0, IP_PKTINFO, 1); opt(a, 0, IP_RECVTTL, 1); opt(a, 0, IP_RECVTOS, 1); opt(a, 0, IP_RECVORIGDSTADDR, 1);
    for (int i = 0; i < 4; i++) { if (i == 2) continue; to(c, ip[i], 7100, 3); printf("told: %s\n", dg(a)); }
    opt(c, 0, IP_TTL, 9); opt(c, 0, IP_TOS, 0x2e); to(c, ip[0], 7100, 3); printf("TTL 9, TOS 46: %s\n", dg(a)); cm(c, ip[0], 7100, 0, IP_TTL, &t, 4); printf("TTL 77 with the message: %s\n", dg(a)); cm(c, ip[0], 7100, 0, IP_TOS, &t, 1); printf("TOS 77: %s\n", dg(a));
    printf("from 127.0.0.2: %s", rc(pi(a, ip[0], 7101, "127.0.0.2", 0))); printf(" %s\n", dg(c)); printf("through interface 1: %s", rc(pi(a, ip[0], 7101, "0.0.0.0", 1))); printf(" %s\n", dg(c));
    printf("an address that is not ours: %s", rc(pi(a, ip[0], 7101, "9.9.9.9", 0))); printf(", interface 77: %s", rc(pi(a, ip[0], 7101, "0.0.0.0", 77))); printf(", too short: %s", rc(cm(a, ip[0], 7101, 0, IP_PKTINFO, &t, 4))); printf(", TTL 0: %s", (t = 0, rc(cm(a, ip[0], 7101, 0, IP_TTL, &t, 4)))); printf(", unknown: %s", rc(cm(a, ip[0], 7101, 0, 99, &t, 4))); printf(", of another level: %s", rc(cm(a, ip[0], 7101, 77, 99, &t, 4))); printf(", descriptors: %s\n", rc(cm(a, ip[0], 7101, 1, SCM_RIGHTS, &t, 4)));
    dg(c); dg(c); struct sockaddr_in f; socklen_t l = sizeof f; int d = mk(2, "0.0.0.0", 7102); printf("connected: %s", rc(con(d, ip[0], 7100))); getsockname(d, (void *)&f, &l); printf(" has %s:%d", inet_ntoa(f.sin_addr), ntohs(f.sin_port)); f.sin_family = AF_UNSPEC; connect(d, (void *)&f, 16); getsockname(d, (void *)&f, &l); printf(", let go %s:%d\n", inet_ntoa(f.sin_addr), ntohs(f.sin_port));
    con(d, ip[0], 7100); to(c, ip[0], 7102, 4); printf("connected to one, a stranger writes: %s", dg(d)); to(a, ip[0], 7102, 4); printf(", the partner: %s\n", dg(d)); int e = socket(AF_INET, 1, 0); l = mk(1, "0.0.0.0", 7103); listen(l, 5); con(e, "0.0.0.0", 7103); socklen_t k = sizeof f; getpeername(e, (void *)&f, &k); printf("tcp connected to 0.0.0.0: %s", inet_ntoa(f.sin_addr)); getsockname(e, (void *)&f, &k); printf(" from %s\n", inet_ntoa(f.sin_addr));
    e = socket(AF_INET, 2, 0); con(e, "10.0.2.15", 7100); getsockname(e, (void *)&f, &k); printf("to our own address: from %s\n", inet_ntoa(f.sin_addr)); char s[24]; struct iovec v = {b, 9}; struct msghdr m = {0, 0, &v, 1, s, 20}; to(c, ip[0], 7100, 3); printf("too little room for all: %s", rc(recvmsg(a, &m, 0))); printf(" flags %x, %d of 20\n", m.msg_flags, (int)m.msg_controllen);
}

// shutdown() of a listening socket ends whatever waits on it: how libmicrohttpd, and so Mosquitto, stops its thread.
static int lsn; static char woke[80]; static int kind;
static void *waiter(void *x) {
    if (kind == 0) { struct pollfd p = {lsn, POLLIN}; int r = poll(&p, 1, 1500); sprintf(woke, "poll %d %x", r, p.revents); }
    else if (kind == 1) { int e = epoll_create1(0); struct epoll_event v = {EPOLLIN | EPOLLRDHUP | (x ? EPOLLET : 0)}; epoll_ctl(e, 1, lsn, &v); int r = epoll_wait(e, &v, 1, 1500); sprintf(woke, "epoll %d %x", r, r ? v.events : 0); }
    else { struct timeval t = {1, 500000}; setsockopt(lsn, 1, SO_RCVTIMEO, &t, sizeof t); sprintf(woke, "accept %s", accept(lsn, 0, 0) < 0 ? en() : "ok"); }
}
static void shut(void) {
    for (int un = 0; un < 2; un++) for (int how = 0; how < 3; how++) for (kind = 0; kind < 3; kind++) {
        struct sockaddr_un u = {AF_UNIX, "/tmp/shut"}; unlink(u.sun_path); if (un) { lsn = socket(AF_UNIX, 1, 0); bind(lsn, (void *)&u, sizeof u); } else lsn = mk(1, "127.0.0.1", 7200 + how * 3 + kind);
        int p = portof(lsn), q = socket(un ? 1 : 2, 1, 0); listen(lsn, 5); pthread_t t; pthread_create(&t, 0, waiter, 0); usleep(50000); if (how == 1) { int w = socket(un ? 1 : 2, 1, 0); shutdown(lsn, how); if (un) connect(w, (void *)&u, sizeof u); else con(w, "127.0.0.1", p); } else printf("%s shutdown %d: %s; ", un ? "unix" : "tcp", how, rc(shutdown(lsn, how))); pthread_join(t, 0);
        if (how == 1) { printf("%s shutdown 1 and a client: %s\n", un ? "unix" : "tcp", woke); close(lsn); continue; }
        printf("%s", woke); printf(", a client then: %s", rc(un ? connect(q, (void *)&u, sizeof u) : con(q, "127.0.0.1", p))); printf(", accept %s", rc(accept(lsn, 0, 0))); if (!un) { printf(", again: listen %s", rc(listen(lsn, 5))); q = socket(2, 1, 0); printf(" client %s", rc(con(q, "127.0.0.1", p))); } printf("\n"); close(lsn);
    }
    int l = mk(1, "127.0.0.1", 7230), c = socket(2, 1, 0); listen(l, 5); con(c, "127.0.0.1", 7230); shutdown(l, 2); char b; printf("a client not accepted yet: %s", rc(read(c, &b, 1))); struct pollfd p = {c, POLLIN | POLLOUT | POLLRDHUP}; poll(&p, 1, 0); printf(" %x\n", p.revents);
    l = mk(1, "127.0.0.1", 7231); listen(l, 5); int e = epoll_create1(0); struct epoll_event v = {EPOLLIN | EPOLLET}; epoll_ctl(e, 1, l, &v); printf("edge: %d", epoll_wait(e, &v, 1, 0)); shutdown(l, 2); int r = epoll_wait(e, &v, 1, 100); printf(" %d %x, again %d\n", r, v.events, epoll_wait(e, &v, 1, 0));
}
// A unix datagram socket whose partner is full is not writable, and is told when there is room. anyio, systemd and syslog clients rely on it.
static int dgs(const char *n) { struct sockaddr_un u = {AF_UNIX}; strcpy(u.sun_path + 1, n); int s = socket(1, SOCK_DGRAM | SOCK_NONBLOCK, 0); return bind(s, (void *)&u, 3 + strlen(n)) ? -1 : s; }
static int dgc(int s, const char *n) { struct sockaddr_un u = {AF_UNIX}; strcpy(u.sun_path + 1, n); return connect(s, (void *)&u, 3 + strlen(n)); }
static int dsk; static void *reader(void *x) { char b[99]; usleep(50000); while (recv(dsk, b, 99, MSG_DONTWAIT) >= 0); return 0; }
static void full(void) {
    char b[300000] = {0}; for (int mode = 0; mode < 4; mode++) { // connected, connected both ways, not connected, a small buffer
        char n[9]; sprintf(n, "full%d", mode); int d = dsk = dgs(n), s = mode == 1 ? (sprintf(n, "ful%d", 9), dgs(n)) : socket(1, SOCK_DGRAM | SOCK_NONBLOCK, 0), k = 0; struct sockaddr_un u = {AF_UNIX}; sprintf(u.sun_path + 1, "full%d", mode); if (mode == 3) opt(s, 1, SO_SNDBUF, 1024); if (mode != 2) connect(s, (void *)&u, 8); if (mode == 1) dgc(d, n);
        while (k < 3000 && sendto(s, b, 64, 0, mode == 2 ? (void *)&u : 0, mode == 2 ? 8 : 0) > 0) k++; printf("mode %d: %s after %s", mode, en(), k == 11 ? "11" : k > 11 ? "more" : "less");
        struct pollfd p = {s, POLLOUT}; poll(&p, 1, 0); printf(", writable %x", p.revents); int e = epoll_create1(0); struct epoll_event v = {EPOLLOUT | EPOLLET}; epoll_ctl(e, 1, s, &v); epoll_wait(e, &v, 1, 0); pthread_t t; pthread_create(&t, 0, reader, 0); v.events = 0; int r = epoll_wait(e, &v, 1, 1000); printf(", told of room: %d %x", r, r ? v.events : 0); pthread_join(t, 0); poll(&p, 1, 0); printf(", then %x\n", p.revents);
    }
    int d = dsk = dgs("fullb"), s = socket(1, SOCK_DGRAM, 0); dgc(s, "fullb"); for (int i = 0; i < 11; i++) send(s, b, 9, 0); pthread_t t; pthread_create(&t, 0, reader, 0); printf("a sender that waits gets through: %s\n", rc(send(s, b, 9, 0))); pthread_join(t, 0);
    struct timeval w = {0, 50000}; setsockopt(s, 1, SO_SNDTIMEO, &w, sizeof w); int k = 0; while (k < 99 && send(s, b, 9, 0) == 9) k++; printf("one with a limit: %s\n", en()); int e = epoll_create1(0); struct epoll_event v = {EPOLLOUT}; epoll_ctl(e, 1, s, &v); printf("epoll %d", epoll_wait(e, &v, 1, 0)); close(d); int r = epoll_wait(e, &v, 1, 500); printf(", the receiver closes: %d %x", r, r ? v.events : 0); printf(", %s", rc(send(s, b, 9, 0))); printf(", %s\n", rc(send(s, b, 9, 0)));
    int p[2]; socketpair(1, SOCK_DGRAM | SOCK_NONBLOCK, 0, p); printf("sizes: %s", rc(send(p[0], b, 212960, 0))); printf(" %s", rc(send(p[0], b, 212961, 0))); printf(", the next: %s\n", rc(send(p[0], b, 1, 0)));
}
// The end of a connection: the first send after the partner closed is taken, an early answer can still be read.
static int A, B; static void pr(int port) { int l = mk(1, "127.0.0.1", port); listen(l, 5); A = socket(2, 1, 0); con(A, "127.0.0.1", port); B = accept(l, 0, 0); close(l); struct timeval w = {0, 50000}; setsockopt(A, 1, SO_RCVTIMEO, &w, sizeof w); setsockopt(B, 1, SO_RCVTIMEO, &w, sizeof w); }
static const char *pl(int s) { static char b[4][16]; static int i; i = (i + 1) % 4; struct pollfd p = {s, POLLIN | POLLOUT | POLLRDHUP}; poll(&p, 1, 0); sprintf(b[i], "<%x>", p.revents); return b[i]; }
static void ends(void) {
    char b[100]; pr(7300); close(B); printf("send after close: %s", rc(send(A, b, 5, 0))); printf(" %s, %s", pl(A), rc(send(A, b, 5, 0))); printf(", read %s\n", rc(read(A, b, 5)));
    pr(7301); send(B, "answer", 6, 0); close(B); printf("answer, close: %s", rc(send(A, b, 5, 0))); printf(" %s", pl(A)); printf(" read %s", rc(read(A, b, 9))); printf(" %s\n", rc(read(A, b, 9)));
    pr(7302); send(A, b, 5, 0); send(B, "answer", 6, 0); close(B); printf("closed with unread data: %s read %s", pl(A), rc(read(A, b, 9))); printf(" %s", rc(read(A, b, 9))); printf(" %s\n", rc(read(A, b, 9)));
    pr(7303); shutdown(B, 0); printf("nobody reads there: %s %s", rc(send(A, b, 5, 0)), pl(B)); printf(" read %s", rc(read(B, b, 9))); printf(" %s\n", rc(read(B, b, 9)));
    pr(7304); shutdown(B, 2); printf("shut both ways: %s", rc(send(A, b, 5, 0))); printf(" %s %s", pl(A), pl(B)); printf(" %s\n", rc(send(A, b, 5, MSG_NOSIGNAL)));
    pr(7305); shutdown(A, 1); shutdown(B, 1); struct sockaddr_in f; socklen_t l = sizeof f; printf("both ended: %s %s", pl(A), pl(B)); printf(" partner %s", rc(getpeername(A, (void *)&f, &l))); printf(" shutdown %s read %s\n", rc(shutdown(A, 2)), rc(read(A, b, 9)));
    pr(7306); struct linger g = {1, 0}; setsockopt(B, 1, SO_LINGER, &g, sizeof g); close(B); int x; l = 4; printf("linger 0: %s", pl(A)); getsockopt(A, 1, SO_ERROR, &x, &l); printf(" error %d", x); printf(" read %s send %s\n", rc(read(A, b, 9)), rc(send(A, b, 5, 0)));
    int p[2]; for (int ty = 1; ty < 6; ty += ty == 1 ? 1 : 3) { socketpair(1, ty, 0, p); struct timeval w = {0, 20000}; setsockopt(p[0], 1, SO_RCVTIMEO, &w, sizeof w); send(p[1], "bye", 3, 0); close(p[1]); printf("unix %d: %s send %s", ty, pl(p[0]), rc(send(p[0], b, 5, 0))); printf(" %s", rc(send(p[0], b, 5, 0))); printf(" read %s", rc(read(p[0], b, 9))); printf(" %s", rc(recv(p[0], b, 9, MSG_DONTWAIT)));
        socketpair(1, ty, 0, p); send(p[0], "x", 1, 0); close(p[1]); printf(", unread: %s", pl(p[0])); printf(" %s", rc(recv(p[0], b, 9, MSG_DONTWAIT))); printf(" %s\n", rc(recv(p[0], b, 9, MSG_DONTWAIT))); }
    int l0 = mk(1, "127.0.0.1", 7307), s = socket(2, SOCK_STREAM | SOCK_NONBLOCK, 0); listen(l0, 1); struct timeval w2 = {0, 30000}; setsockopt(l0, 1, SO_RCVTIMEO, &w2, sizeof w2); printf("accept with a limit: %s\n", rc(accept(l0, 0, 0))); printf("refused: %s", rc(con(s, "127.0.0.1", 7399))); printf(" %s %s", pl(s), rc(con(s, "127.0.0.1", 7399))); printf(" %s", pl(s)); printf(" then %s", rc(con(s, "127.0.0.1", 7307))); printf(" %s\n", rc(con(s, "127.0.0.1", 7307)));
}
// Options that change what is sent or told: QUIC servers send with UDP_SEGMENT, tracers and chrony read times, ping and traceroute the error queue.
static const char *full_dg(int s, int fl) { // one datagram with all that is told about it
    static char o[900]; static char b[70000]; char c[600]; struct sockaddr_in f = {0}; struct iovec v = {b, sizeof b}; struct msghdr m = {&f, sizeof f, &v, 1, c, sizeof c}; long r = recvmsg(s, &m, MSG_DONTWAIT | fl); if (r < 0) return en(); char *e = o + sprintf(o, "%ld", r);
    for (long i = 1; i < r; i++) if (b[i] != (char)(b[0] + i)) { e += sprintf(e, " BYTES WRONG"); break; } if (m.msg_flags) e += sprintf(e, " flags %x", m.msg_flags);
    for (struct cmsghdr *h = CMSG_FIRSTHDR(&m); h; h = CMSG_NXTHDR(&m, h)) { unsigned char *d = CMSG_DATA(h); e += sprintf(e, " [%d %d", h->cmsg_level, h->cmsg_type);
        if (h->cmsg_level == 1 && (h->cmsg_type == SO_TIMESTAMP || h->cmsg_type == SO_TIMESTAMPNS)) { struct timespec t, n; memcpy(&t, d, 16); clock_gettime(CLOCK_REALTIME, &n); if (h->cmsg_type == SO_TIMESTAMP) t.tv_nsec *= 1000; long a = (n.tv_sec - t.tv_sec) * 1000000 + (n.tv_nsec - t.tv_nsec) / 1000; e += sprintf(e, a > -10 && a < 30000 ? " now" : a >= 30000 && a < 900000 ? " a while ago" : " WRONG %ld", a); }
        else if (h->cmsg_type == IP_RECVERR && h->cmsg_level == 0) { struct sock_extended_err *x = (void *)d; struct sockaddr_in *w = (void *)(x + 1); e += sprintf(e, " errno %d origin %d type %d code %d info %d by %d %s:%d, to %s", x->ee_errno, x->ee_origin, x->ee_type, x->ee_code, x->ee_info, w->sin_family, inet_ntoa(w->sin_addr), ntohs(w->sin_port), inet_ntoa(f.sin_addr)); }
        else e += sprintf(e, " %d", *(int *)d); e += sprintf(e, "]"); } return o; }
static int seg(int s, int n, int g, int more) { static char b[70000]; for (int i = 0; i < n; i++) b[i] = i; char c[CMSG_SPACE(2)] = {0}; struct iovec v = {b, n}; struct msghdr m = {0, 0, &v, 1, g >= 0 ? c : 0, g >= 0 ? sizeof c : 0}; if (g >= 0) { struct cmsghdr *h = CMSG_FIRSTHDR(&m); h->cmsg_level = 17; h->cmsg_type = UDP_SEGMENT; h->cmsg_len = CMSG_LEN(2); *(short *)CMSG_DATA(h) = g; } return sendmsg(s, &m, more ? MSG_MORE : 0); }
static char big[70000];
static void options(void) {
    int u = mk(2, "127.0.0.1", 7400), s = socket(2, 2, 0); con(s, "127.0.0.1", 7400); printf("segments: send %s, get", rc(seg(s, 2500, 1000, 0))); for (int i = 0; i < 4; i++) printf(" %s", full_dg(u, 0)); puts("");
    printf("too many: %s", rc(seg(s, 1290, 10, 0))); printf(", as many as go: %s", rc(seg(s, 1280, 10, 0))); int n = 0; while (recv(u, &(char[99]){0}, 99, MSG_DONTWAIT) == 10) n++; printf(" in %d", n); printf(", too large: %s\n", rc(seg(s, 65507, 65508 - 0, 0)));
    opt(u, 17, 104, 1); seg(s, 2500, 1000, 0); printf("UDP_GRO: %s, then %s", full_dg(u, 0), "") ; printf("%s\n", full_dg(u, 0)); seg(s, 700, 1000, 0); printf("one is no group: %s\n", full_dg(u, 0)); opt(u, 17, 104, 0);
    opt(s, 17, UDP_SEGMENT, 500); printf("as an option: %s", rc(seg(s, 900, -1, 0))); printf(" %s", full_dg(u, 0)); printf(" %s\n", full_dg(u, 0)); opt(s, 17, UDP_SEGMENT, 0);
    seg(s, 100, -1, 1); printf("MSG_MORE: %s", full_dg(u, 0)); send(s, &(char){100}, 1, 0); printf(" then %s\n", full_dg(u, 0)); opt(s, 17, UDP_CORK, 1); seg(s, 50, -1, 0); printf("UDP_CORK: %s", full_dg(u, 0)); opt(s, 17, UDP_CORK, 0); printf(" then %s\n", full_dg(u, 0));
    opt(u, 1, SO_TIMESTAMPNS, 1); usleep(100000); /* Linux switches its clock on a little later */ seg(s, 5, -1, 0); usleep(60000); printf("times: %s", full_dg(u, 0)); opt(u, 1, SO_TIMESTAMP, 1); seg(s, 5, -1, 0); printf(" %s", full_dg(u, 0)); int x = 9; socklen_t l = 4; getsockopt(u, 1, SO_TIMESTAMPNS, &x, &l); printf(" the first is %s\n", x ? "on" : "off"); opt(u, 1, SO_TIMESTAMP, 0);
    int e = socket(2, 2, 0); opt(e, 0, IP_RECVERR, 1); struct sockaddr_in a = in("127.0.0.1", 7499); char b[600]; for (int i = 0; i < 600; i++) b[i] = i; printf("nobody there: %s", rc(sendto(e, b, 600, 0, (void *)&a, sizeof a))); printf(" %s", pl(e)); printf(" %s", rc(sendto(e, b, 6, 0, (void *)&a, sizeof a))); printf(" %s, queue: %s\n", pl(e), full_dg(e, MSG_ERRQUEUE)); printf("  and %s", full_dg(e, MSG_ERRQUEUE)); printf(" %s\n", pl(e));
    printf("too long: %s", rc(sendto(e, big, 65508, 0, (void *)&a, sizeof a))); printf(" %s, queue: %s\n", pl(e), full_dg(e, MSG_ERRQUEUE)); int q = socket(2, 2, 0); con(q, "127.0.0.1", 7499); send(q, b, 5, 0); printf("connected, not asked: %s", full_dg(q, MSG_ERRQUEUE)); printf(" %s\n", rc(recv(q, b, 5, MSG_DONTWAIT)));
    int d = mk(2, "127.0.0.1", 7401); opt(d, 1, SO_RXQ_OVFL, 1); opt(d, 1, SO_RCVBUF, 1); con(s, "127.0.0.1", 7401); for (int i = 0; i < 50; i++) seg(s, 300, -1, 0); n = 0; while (recv(d, b, 600, MSG_DONTWAIT) == 300) n++; printf("a small SO_RCVBUF holds %s", n > 0 && n < 10 ? "a few" : "TOO MANY"); seg(s, 9, -1, 0); { char *t = strstr(full_dg(d, 0), "[1 40 "); printf(", and the rest is counted: %s\n", t && atoi(t + 6) == 50 - n ? "yes" : "NO"); }
    pr(7402); opt(B, 1, SO_RCVLOWAT, 10); send(A, b, 9, 0); usleep(2000); printf("SO_RCVLOWAT: %s", pl(B)); send(A, b, 1, 0); usleep(2000); printf(" %s\n", pl(B)); struct sock_filter f[] = {{6, 0, 0, 0}}; struct sock_fprog fp = {1, f};
    int g = socket(2, 2, 0); opt(g, 0, IP_TTL, 7); opt(g, 0, IP_TOS, 0x20); opt(u, 0, IP_RECVTTL, 1); opt(u, 0, IP_RECVTOS, 1); to(g, "127.0.0.1", 7400, 1); printf("TTL and TOS as options: %s\n", dg(u));
}
static struct { const char *n; void (*f)(void); } T[] = {{"reuseport", reuseport}, {"way", way}, {"shut", shut}, {"full", full}, {"ends", ends}, {"options", options}, /*more*/ {0, 0}};
int main(int n, char **a) {
    signal(SIGPIPE, SIG_IGN); setvbuf(stdout, 0, _IOLBF, 0);
    for (int i = 0; T[i].n; i++) { int w = n < 2; for (int j = 1; j < n; j++) w |= !strcmp(a[j], T[i].n); if (!w) continue; printf("== %s\n", T[i].n); fflush(stdout); int p = fork(), st; if (!p) { alarm(20); T[i].f(); fflush(stdout); _exit(0); } waitpid(p, &st, 0); if (st) printf("ended with %x\n", st); }
}
