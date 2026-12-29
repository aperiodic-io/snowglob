// Socket options and what goes beside a message. `socks`: behaviour, same output as natively. `socks table`: every option of every level,
// one per line, for table.py: we may refuse what Linux takes, never the other way round, and a value taken must be read back the same.
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <poll.h>
#include <sched.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#define E(x) ({ errno = 0; long r_ = (long)(x); r_ == -1 ? -errno : r_; })
#define KID(...) do { fflush(stdout); if (!fork()) { __VA_ARGS__; fflush(stdout); _exit(0); } wait(0); } while (0)
static long seti(int s, int l, int n, int v) { return E(setsockopt(s, l, n, &v, 4)); }
static int geti(int s, int l, int n) { int v = -99; socklen_t k = 4; return getsockopt(s, l, n, &v, &k) ? -errno : v; }
static void table(void) {
    int t[][2] = {{AF_INET, SOCK_STREAM}, {AF_INET, SOCK_DGRAM}, {AF_UNIX, SOCK_STREAM}, {AF_UNIX, SOCK_DGRAM}, {AF_UNIX, SOCK_SEQPACKET}, {AF_INET6, SOCK_STREAM}, {AF_INET6, SOCK_DGRAM}, {AF_NETLINK, SOCK_DGRAM}};
    int lv[] = {1, 0, 6, 17, 41, 270, 99, -1}, vals[] = {0, 1, 2, 7, 64, 255, 256, 40000, -1, -2};
    for (int i = 0; i < 8; i++) { if (i == 7) unshare(CLONE_NEWUSER | CLONE_NEWNET); /* netlink: only there */ for (int k = 0; k < 8; k++) for (int n = 0; n < 128; n++) {
        int s = socket(t[i][0], t[i][1], 0); if (s < 0) continue;
        unsigned char g[64] = {0}; socklen_t gl = 64; long r = E(getsockopt(s, lv[k], n, g, &gl));
        printf("%d/%d %d %d get %ld %u %d\n", t[i][0], t[i][1], lv[k], n, r, r ? 0 : gl, r ? 0 : *(int *)g); close(s);
        for (int v = 0; v < 10; v++) { s = socket(t[i][0], t[i][1], 0); r = seti(s, lv[k], n, vals[v]); printf("%d/%d %d %d set%d %ld 4 %d\n", t[i][0], t[i][1], lv[k], n, vals[v], r, r ? 0 : geti(s, lv[k], n)); close(s); }
    } }
}
static struct sockaddr_in at(const char *ip, int port) { struct sockaddr_in a = {AF_INET, htons(port)}; a.sin_addr.s_addr = inet_addr(ip); return a; }
static int port(int s) { struct sockaddr_in a; socklen_t l = sizeof a; getsockname(s, (void *)&a, &l); return ntohs(a.sin_port); }
// send with one control message of these bytes; n < 0: none
static long with(int s, struct sockaddr_in *to, int level, int type, const void *d, int n) {
    char b[8] = "hello", c[256] = {0}; struct iovec v = {b, 5}; struct msghdr m = {to, to ? sizeof *to : 0, &v, 1};
    if (n >= 0) { m.msg_control = c; m.msg_controllen = CMSG_SPACE(n); struct cmsghdr *h = CMSG_FIRSTHDR(&m); h->cmsg_level = level; h->cmsg_type = type; h->cmsg_len = CMSG_LEN(n); memcpy(CMSG_DATA(h), d, n); }
    return E(sendmsg(s, &m, 0));
}
static void show(int s, int room) {
    char b[64], c[512]; struct sockaddr_in f; struct iovec v = {b, 64}; struct msghdr m = {&f, sizeof f, &v, 1, c, room}; long n = E(recvmsg(s, &m, MSG_DONTWAIT));
    printf("  got %ld flags %x", n, n < 0 ? 0 : m.msg_flags); if (n >= 0 && m.msg_namelen == sizeof f) printf(" from %s", inet_ntoa(f.sin_addr));
    if (n >= 0) for (struct cmsghdr *h = CMSG_FIRSTHDR(&m); h; h = CMSG_NXTHDR(&m, h)) {
        void *d = CMSG_DATA(h); int k = h->cmsg_len - CMSG_LEN(0); printf(" [%d %d len %d", h->cmsg_level, h->cmsg_type, k);
        if (h->cmsg_level == 0 && h->cmsg_type == 8) { struct in_pktinfo *p = d; printf(": dev %d %s", p->ipi_ifindex, inet_ntoa(p->ipi_spec_dst)); printf(" %s", inet_ntoa(p->ipi_addr)); }
        else if (h->cmsg_level == 0) printf(": %d", k == 1 ? *(unsigned char *)d : *(int *)d);
        else if (h->cmsg_type == 2) { struct ucred *u = d; printf(": pid %s uid %d gid %d", u->pid == getpid() ? "mine" : u->pid == getppid() ? "parent" : u->pid ? "other" : "0", u->uid, u->gid); }
        else if (h->cmsg_type == 29 || h->cmsg_type == 35) { long *x = d; printf(": %s", labs(x[0] - time(0)) < 3 && x[1] >= 0 && x[1] < (h->cmsg_type == 29 ? 1000000 : 1000000000) ? "now" : "WRONG"); }
        putchar(']'); }
    puts("");
}
int main(int argc, char **argv) {
    if (argc > 1) { table(); return 0; }
    int one = 1; alarm(30);
    puts("udp"); int r = socket(AF_INET, SOCK_DGRAM, 0), s = socket(AF_INET, SOCK_DGRAM, 0); struct sockaddr_in a = at("0.0.0.0", 0); bind(r, (void *)&a, sizeof a); a = at("127.0.0.1", port(r));
    with(s, &a, 0, 0, 0, -1); show(r, 512);
    seti(r, 0, IP_PKTINFO, 1); seti(r, 0, IP_RECVTTL, 1); seti(r, 0, IP_RECVTOS, 1); seti(r, 1, SO_TIMESTAMP, 1);
    with(s, &a, 0, 0, 0, -1); show(r, 512); seti(s, 0, IP_TOS, 0xb8); seti(s, 0, IP_TTL, 9); seti(r, 1, SO_TIMESTAMPNS, 1); printf("times %d %d\n", geti(r, 1, 29), geti(r, 1, 35));
    struct sockaddr_in a5 = at("127.0.0.5", port(r)); with(s, &a5, 0, 0, 0, -1); show(r, 512);
    with(s, &a, 0, 0, 0, -1); show(r, 40); with(s, &a, 0, 0, 0, -1); show(r, 0);
    int ttl = 3, tos = 4; struct in_pktinfo pi = {0, {inet_addr("127.0.0.9")}, {0}}, bad = {0, {inet_addr("8.8.8.8")}, {0}}; unsigned short seg = 2;
    printf("ttl %ld\n", with(s, &a, 0, IP_TTL, &ttl, 4)); show(r, 512); printf("tos %ld\n", with(s, &a, 0, IP_TOS, &tos, 4)); show(r, 512);
    printf("source %ld\n", with(s, &a, 0, IP_PKTINFO, &pi, sizeof pi)); show(r, 512); printf("not mine %ld\n", with(s, &a, 0, IP_PKTINFO, &bad, sizeof bad));
    ttl = 0; printf("ttl 0 %ld, unknown %ld, udp %ld, socket %ld, files %ld\n", with(s, &a, 0, IP_TTL, &ttl, 4), with(s, &a, 0, 99, &ttl, 4), with(s, &a, 17, 77, &seg, 2), with(s, &a, 1, 99, &ttl, 4), with(s, &a, 1, SCM_RIGHTS, &one, 4)); show(r, 512);
    int w = socket(AF_INET, SOCK_DGRAM, 0); struct sockaddr_in any = at("0.0.0.0", 0); bind(w, (void *)&any, sizeof any); with(w, &a, 0, 0, 0, -1); show(r, 512);
    puts("options"); struct { int x, y; } lg = {5, 7}; printf("linger %ld", E(setsockopt(s, 1, 13, &lg, 8))); socklen_t k = 8; lg.x = lg.y = 0; getsockopt(s, 1, 13, &lg, &k); printf(" %d %d", lg.x, lg.y);
    int t = socket(AF_INET, SOCK_STREAM, 0); char name[16] = {0}; k = 16; printf(", congestion %ld", E(setsockopt(t, 6, 13, "reno", 4))); getsockopt(t, 6, 13, name, &k); printf(" %s %u, none such %ld, ulp %ld", name, k, E(setsockopt(t, 6, 13, "nope", 4)), E(setsockopt(t, 6, 31, "none", 4)));
    unsigned char c1 = 0x20; printf(", a byte %ld", E(setsockopt(s, 0, IP_TOS, &c1, 1))); k = 1; c1 = 0; getsockopt(s, 0, IP_TOS, &c1, &k); printf(" %x %u", c1, k); k = 0; printf(", options %ld", E(getsockopt(s, 0, IP_OPTIONS, name, &k))); printf(" %u\n", k);
    printf("device %ld %ld", E(setsockopt(s, 1, SO_BINDTODEVICE, "nope0", 6)), E(setsockopt(s, 1, SO_BINDTODEVICE, "", 0))); k = 16; printf(" %ld", E(getsockopt(s, 1, SO_BINDTODEVICE, name, &k))); printf(" %u", k);
    printf(", detach %ld, lock %ld", seti(s, 1, SO_DETACH_FILTER, 0), seti(s, 1, SO_LOCK_FILTER, 1)); struct { unsigned short n; void *f; } fp = {1, (long[]){6 | 0xffffLL << 32}}; printf(" unlock %ld attach %ld detach %ld", seti(s, 1, SO_LOCK_FILTER, 0), E(setsockopt(s, 1, SO_ATTACH_FILTER, &fp, sizeof fp)), seti(s, 1, SO_DETACH_FILTER, 0));
    printf(", short %ld, no memory %ld, level %ld %ld\n", E(setsockopt(s, 1, 2, &one, 2)), E(setsockopt(s, 1, 2, (void *)8, 4)), seti(s, 77, 1, 1), seti(s, 6, 1, 1));
    struct timeval tv = {0, 2000000}; printf("time: too many us %ld", E(setsockopt(s, 1, SO_RCVTIMEO, &tv, 16))); tv.tv_sec = -5; tv.tv_usec = 0; printf(", negative %ld", E(setsockopt(s, 1, SO_RCVTIMEO, &tv, 16))); char x[8]; printf(" then %ld\n", E(recv(s, x, 1, 0)));
    puts("device"); { int l = socket(AF_INET, SOCK_STREAM, 0), c = socket(AF_INET, SOCK_STREAM, 0); struct sockaddr_in a = at("127.0.0.1", 0); bind(l, (void *)&a, sizeof a); listen(l, 1); a.sin_port = htons(port(l));
      printf("lo %ld", E(setsockopt(l, 1, SO_BINDTODEVICE, "lo", 3))); setsockopt(c, 1, SO_BINDTODEVICE, "lo", 2); k = 16; printf(", is %ld", E(getsockopt(c, 1, SO_BINDTODEVICE, name, &k))); printf(" %s %u, number %d", name, k, geti(c, 1, 62)); k = 8; printf(", little room %ld", E(getsockopt(c, 1, SO_BINDTODEVICE, name, &k)));
      printf(", connect %ld", E(connect(c, (void *)&a, sizeof a))); printf(", again %ld", E(setsockopt(c, 1, SO_BINDTODEVICE, "", 0))); puts(""); }
    puts("lowat"); int l = socket(AF_INET, SOCK_STREAM, 0), c = t; a = at("127.0.0.1", 0); bind(l, (void *)&a, sizeof a); listen(l, 1); a.sin_port = htons(port(l)); connect(c, (void *)&a, sizeof a); int q = accept(l, 0, 0);
    seti(q, 1, SO_RCVLOWAT, 5); if (write(c, "abc", 3) != 3) return 1; struct pollfd pf = {q, POLLIN}; printf("poll with 3 of 5: %d", poll(&pf, 1, 30)); if (write(c, "de", 2) != 2) return 1; printf(", with 5: %d", poll(&pf, 1, 1000));
    char buf[64]; printf(", read %ld", E(read(q, buf, 64))); if (write(c, "xy", 2) != 2) return 1; printf(", without waiting %ld", E(recv(q, buf, 64, MSG_DONTWAIT)));
    fflush(stdout); if (!fork()) { if (write(c, "1", 1) + write(c, "2", 1) != 2) _exit(1); usleep(20000); if (write(c, "345", 3) != 3) _exit(1); _exit(0); } printf(", read waits for %ld\n", E(read(q, buf, 64))); wait(0);
    puts("credentials"); int p[2]; int ty[] = {SOCK_STREAM, SOCK_DGRAM, SOCK_SEQPACKET};
    for (int i = 0; i < 3; i++) {
        socketpair(AF_UNIX, ty[i], 0, p); seti(p[1], 1, SO_PASSCRED, 1); if (write(p[0], "one", 3) != 3) return 1; show(p[1], 512);
        struct ucred u = {getpid(), getuid(), getgid()}; printf("mine %ld", with(p[0], 0, 1, SCM_CREDENTIALS, &u, 12)); u.uid++; printf(", another user %ld", with(p[0], 0, 1, SCM_CREDENTIALS, &u, 12)); u.uid--; u.gid++; printf(", group %ld", with(p[0], 0, 1, SCM_CREDENTIALS, &u, 12)); u.gid--; int hold[2]; if (pipe(hold)) return 1; fflush(stdout); pid_t other = fork(); if (!other) { close(hold[1]); if (read(hold[0], name, 1)) {} _exit(0); } u.pid = other; printf(", process %ld", with(p[0], 0, 1, SCM_CREDENTIALS, &u, 12)); u.pid = getpid(); printf(", short %ld, unknown %ld\n", with(p[0], 0, 1, SCM_CREDENTIALS, &u, 8), with(p[0], 0, 1, 99, &u, 12)); close(hold[0]); close(hold[1]); waitpid(other, 0, 0);
        show(p[1], 512); KID(if (write(p[0], "kid", 3) != 3) _exit(1)); if (write(p[0], "me", 2) != 2) return 1; KID(usleep(1); show(p[1], 512)); show(p[1], 512); show(p[1], 512);
    }
    return 0;
}
