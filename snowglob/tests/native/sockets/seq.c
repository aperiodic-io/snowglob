// seq FILE [flush|late|TIMES]: runs sequences of socket calls, one call a line, a line "." ends one ("late": who waits in the background goes first, before poll looks); prints what each call returned and what poll says about every socket after it.
// Nothing printed depends on time, numbers of descriptors or ephemeral ports, so the output natively and in snowglob can be compared byte by byte.
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <linux/errqueue.h>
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
#include <sys/socket.h>
#include <sys/time.h>
#include <sys/uio.h>
#include <sys/un.h>
#include <time.h>
#include <unistd.h>
#define N 10
#define DIR_ "/tmp/s"
static int fd[N], ep = -1, base, eph[64], neph; static volatile int pipes; static unsigned char ctr; static long filled[N];
static unsigned char big[300000];
static void onpipe(int s) { pipes++; }
static void nop(int s) {}
static const char *en(int e) { static const char *n; n = strerrorname_np(e); return n ? n : "?"; }
static void port(char *o, int p) {
    if (!p) strcpy(o, "0"); else if (p >= base && p < base + 3) sprintf(o, "p%d", p - base);
    else { int i; for (i = 0; i < neph && eph[i] != p; i++); if (i == neph && neph < 64) eph[neph++] = p; sprintf(o, "e%d", i); }
}
static void name(char *o, struct sockaddr_storage *a, socklen_t l) {
    if (l == 0) { strcpy(o, "none"); return; } char p[16];
    if (a->ss_family == AF_INET) { struct sockaddr_in *i = (void *)a; port(p, ntohs(i->sin_port)); sprintf(o, "%s:%s", inet_ntoa(i->sin_addr), p); }
    else if (a->ss_family == AF_UNIX) { char *s = ((struct sockaddr_un *)a)->sun_path; if (l <= 2) strcpy(o, "unix"); else if (*s) sprintf(o, "%.*s", (int)l - 2, s); else if (s[1] == 'k') sprintf(o, "@k%c", s[2]); else sprintf(o, "@auto%d", l); }
    else sprintf(o, "family%d/%d", a->ss_family, l);
}
static socklen_t mkaddr(int k, int v, struct sockaddr_storage *a) {
    struct sockaddr_in *i = (void *)a; struct sockaddr_un *u = (void *)a; memset(a, 0, sizeof *a); socklen_t l = sizeof *i; i->sin_family = AF_INET; i->sin_port = htons(base + v % 3);
    static const char *ip[] = {"127.0.0.1", "0.0.0.0", "127.0.0.2", "10.0.2.15"};
    if (k < 4) i->sin_addr.s_addr = inet_addr(ip[k]);
    else if (k < 6) { i->sin_addr.s_addr = inet_addr(ip[k - 4]); i->sin_port = 0; }
    else if (k == 6) { u->sun_family = AF_UNIX; sprintf(u->sun_path, DIR_ "%d", v % 3); l = 2 + strlen(u->sun_path) + 1; }
    else if (k == 7) { u->sun_family = AF_UNIX; *u->sun_path = 0; sprintf(u->sun_path + 1, "k%d-%05d", v % 3, base); l = 2 + 1 + strlen(u->sun_path + 1); }
    else if (k == 8) { a->ss_family = AF_UNSPEC; }
    else if (k == 9) { u->sun_family = AF_UNIX; l = 2; }
    else { l = sizeof *a; memset(a, 0, l); if ((k == 10 ? getsockname : getpeername)(fd[v % N], (void *)a, &l)) { i->sin_family = AF_INET; i->sin_addr.s_addr = inet_addr("127.0.0.1"); i->sin_port = htons(base); l = sizeof *i; } }
    return l;
}
// How often longer than usual everything waits that waits for a time (the last argument): a slow host needs it to say the same as Linux did.
static int slow = 1;
static void timeo(int f, int ms) { int one = 1; setsockopt(f, 6, TCP_NODELAY, &one, 4); /* else small packets wait for each other */  struct timeval t = {0, ms * 1000 * slow}; setsockopt(f, 1, SO_RCVTIMEO, &t, sizeof t); setsockopt(f, 1, SO_SNDTIMEO, &t, sizeof t); }
static unsigned sum(unsigned char *b, long n) { unsigned h = 7; for (long i = 0; i < n; i++) h = h * 31 + b[i]; return h; }
static int put(int t, int f) { if (f < 0) return -1; if (fd[t] >= 0) close(fd[t]); fd[t] = f; filled[t] = 0; return f; }
static char *res(char *o, long r) { if (r < 0) return o + sprintf(o, "%s", en(errno)); return o + sprintf(o, "%ld", r); }
static void cmsgs(char *o, struct msghdr *m, int keep) {
    for (struct cmsghdr *c = CMSG_FIRSTHDR(m); c; c = CMSG_NXTHDR(m, c)) {
        int n = c->cmsg_len - CMSG_LEN(0); o += sprintf(o, " [%d,%d,%d", c->cmsg_level, c->cmsg_type, n); unsigned char *d = CMSG_DATA(c);
        if (c->cmsg_level == 1 && c->cmsg_type == SCM_RIGHTS) { for (int i = 0; i < n / 4; i++) { int f = ((int *)d)[i]; if (i == 0 && keep >= 0) put(keep, f); else close(f); } }
        else if (c->cmsg_level == 1 && c->cmsg_type == SCM_CREDENTIALS) o += sprintf(o, " %s %d", *(int *)d == getpid() ? "me" : *(int *)d ? "other" : "0", n < 8 ? -9 : ((int *)d)[1]);
        else if (c->cmsg_level == 1 && c->cmsg_type != SO_RXQ_OVFL) ; // times
        else if (n < (c->cmsg_level ? 0 : c->cmsg_type == IP_PKTINFO ? 12 : c->cmsg_type == IP_ORIGDSTADDR || c->cmsg_type == IP_RECVERR ? 16 : 0)) ;
        else if (c->cmsg_level == 0 && c->cmsg_type == IP_PKTINFO) { struct in_pktinfo *p = (void *)d; o += sprintf(o, " %d %s", p->ipi_ifindex, inet_ntoa(p->ipi_spec_dst)); o += sprintf(o, " %s", inet_ntoa(p->ipi_addr)); }
        else if (c->cmsg_level == 0 && c->cmsg_type == IP_RECVERR) { struct sock_extended_err *e = (void *)d; o += sprintf(o, " %d %d %d %d ", e->ee_errno, e->ee_origin, e->ee_type, e->ee_code); name(o, (void *)(e + 1), n - 16); o += strlen(o); }
        else if (c->cmsg_level == 0 && c->cmsg_type == IP_ORIGDSTADDR) { *o++ = ' '; name(o, (void *)d, 16); o += strlen(o); }
        else if (n == 1) o += sprintf(o, " %d", *d); else if (n >= 4) o += sprintf(o, " %d", *(int *)d);
        o += sprintf(o, "]");
    }
}
static const int OPT[][2] = {{1, SO_REUSEADDR}, {1, SO_REUSEPORT}, {1, SO_PASSCRED}, {1, SO_SNDBUF}, {1, SO_RCVBUF}, {0, IP_PKTINFO}, {0, IP_RECVTTL}, {0, IP_RECVTOS}, {0, IP_TOS}, {0, IP_TTL}, {0, IP_RECVERR}, {17, UDP_SEGMENT},
    {17, 104}, {1, SO_TIMESTAMP}, {1, SO_TIMESTAMPNS}, {6, TCP_NODELAY}, {1, SO_RCVLOWAT}, {17, UDP_CORK}, {0, IP_RECVORIGDSTADDR}, {0, IP_BIND_ADDRESS_NO_PORT}, {1, SO_ERROR}, {1, SO_ACCEPTCONN}, {1, SO_TYPE}, {1, SO_KEEPALIVE}, {6, TCP_CORK}, {1, SO_RXQ_OVFL}, {0, IP_FREEBIND}};
// Streams buffer less in snowglob, so they get no more than fits in either.
static int stream(int f) { int t = 0; socklen_t l = 4; getsockopt(f, 1, SO_TYPE, &t, &l); return t == 1; }
static void run(char *o, char *op, int *a, int n) {
#define IS(x) !strcmp(op, x)
    *o = 0; struct sockaddr_storage s; socklen_t l; char *e; int A = a[0] >= 0 && a[0] < N ? fd[a[0]] : -1; long r; static __thread unsigned char buf[300000];
    if (IS("sock")) { r = put(a[0], socket(a[1], a[2] | (a[3] ? SOCK_NONBLOCK : 0), 0)); if (r >= 0) timeo(r, 4); res(o, r < 0 ? r : 0); }
    else if (IS("pair")) { int p[2]; r = socketpair(AF_UNIX, a[2] | (a[3] ? SOCK_NONBLOCK : 0), 0, p); if (!r) { put(a[0], p[0]); put(a[1], p[1]); timeo(p[0], 4), timeo(p[1], 4); } res(o, r); }
    else if (IS("bind")) { l = mkaddr(a[1], a[2], &s); res(o, bind(A, (void *)&s, l)); }
    else if (IS("listen")) res(o, listen(A, a[1]));
    else if (IS("connect")) { l = mkaddr(a[1], a[2], &s); res(o, connect(A, (void *)&s, l)); }
    else if (IS("accept")) { l = sizeof s; r = accept4(A, (void *)&s, &l, a[2] ? SOCK_NONBLOCK : 0); if (r >= 0) { timeo(r, 4); put(a[1], r); } e = res(o, r < 0 ? r : 0); if (r >= 0) { *e++ = ' '; name(e, &s, l); } }
    else if (IS("shutdown")) res(o, shutdown(A, a[1]));
    else if (IS("close")) { r = close(A); fd[a[0]] = -1; res(o, r); }
    else if (IS("dup")) { r = put(a[1], dup(A)); res(o, r < 0 ? r : 0); }
    else if (IS("send")) { // slot kind length flags addresskind address extra
        long n = a[2] > sizeof big ? sizeof big : a[2]; if (n > 1000 && stream(A)) n = 1000; for (long i = 0; i < n; i++) buf[i] = ctr++; int f = a[3]; if (stream(A)) f &= ~MSG_MORE; // held back for a while
       
        struct iovec v[2] = {{buf, n / 2}, {buf + n / 2, n - n / 2}}; struct msghdr m = {0}; l = 0; if (a[4] >= 0) l = mkaddr(a[4], a[5], &s);
        char c[256]; memset(c, 0, 256); m.msg_iov = v; m.msg_iovlen = 2; if (l) m.msg_name = &s, m.msg_namelen = l;
        if (a[1] == 0) r = sendto(A, buf, n, f, l ? (void *)&s : 0, l); else if (a[1] == 1) r = write(A, buf, n); else if (a[1] == 2) r = writev(A, v, 2);
        else { m.msg_control = c; struct cmsghdr *h = CMSG_FIRSTHDR((m.msg_controllen = 256, &m)); int d = -1;
            if (a[1] == 3) m.msg_controllen = 0;
            else if (a[1] == 4) { h->cmsg_level = 1; h->cmsg_type = SCM_RIGHTS; h->cmsg_len = CMSG_LEN(4); *(int *)CMSG_DATA(h) = fd[a[6] % N]; m.msg_controllen = CMSG_SPACE(4); }
            else if (a[1] == 5) { h->cmsg_level = 0; h->cmsg_type = IP_PKTINFO; h->cmsg_len = CMSG_LEN(12); struct in_pktinfo p = {0}; p.ipi_spec_dst.s_addr = inet_addr(a[6] == 0 ? "127.0.0.2" : a[6] == 1 ? "10.0.2.15" : a[6] == 2 ? "9.9.9.9" : "0.0.0.0"); memcpy(CMSG_DATA(h), &p, 12); m.msg_controllen = CMSG_SPACE(12); }
            else if (a[1] == 6) { h->cmsg_level = 17; h->cmsg_type = UDP_SEGMENT; h->cmsg_len = CMSG_LEN(2); unsigned short g = a[6]; memcpy(CMSG_DATA(h), &g, 2); m.msg_controllen = CMSG_SPACE(2); }
            else if (a[1] == 7) { h->cmsg_level = 0; h->cmsg_type = a[6] & 1 ? IP_TTL : IP_TOS; h->cmsg_len = CMSG_LEN(4); int t = a[6]; memcpy(CMSG_DATA(h), &t, 4); m.msg_controllen = CMSG_SPACE(4); }
            else if (a[1] == 8) { h->cmsg_level = 1; h->cmsg_type = SCM_CREDENTIALS; h->cmsg_len = CMSG_LEN(12); struct ucred u = {getpid(), a[6], 0}; memcpy(CMSG_DATA(h), &u, 12); m.msg_controllen = CMSG_SPACE(12); }
            r = sendmsg(A, &m, f); }
        res(o, r);
    } else if (IS("recv")) { // slot kind length flags keep
        long n = a[2] > sizeof buf ? sizeof buf : a[2]; int f = a[3] & ~MSG_CMSG_CLOEXEC; l = 0; struct iovec v[2] = {{buf, n / 2}, {buf + n / 2, n - n / 2}}; char c[512]; struct msghdr m = {&s, sizeof s, v, 2, c, sizeof c, 0}; int mf = 0; memset(buf, 0, n); memset(&s, 0, sizeof s);
        if (a[1] == 0) { l = sizeof s; r = recvfrom(A, buf, n, f, (void *)&s, &l); } else if (a[1] == 1) r = read(A, buf, n); else if (a[1] == 2) r = readv(A, v, 2);
        else { if (a[1] == 4) m.msg_controllen = 20; r = recvmsg(A, &m, f); l = m.msg_namelen; mf = m.msg_flags; }
        e = res(o, r); if (r >= 0) { e += sprintf(e, " %08x", sum(buf, r < n ? r : n)); if (a[1] == 0 || a[1] >= 3) { *e++ = ' '; name(e, &s, l); e += strlen(e); } if (a[1] >= 3) { e += sprintf(e, " f%x", mf); cmsgs(e, &m, a[4]); } }
    } else if (IS("fill")) { // slot size: until nothing goes in any more
        long t = 0, k = 0; int st = stream(A); if (st) { l = sizeof s; getsockname(A, (void *)&s, &l); a[1] = s.ss_family == AF_INET ? 60000 : 5000; } memset(buf, 'f', a[1]); while (k < 3000 && (r = send(A, buf, a[1], MSG_DONTWAIT)) > 0) t += r, k++; l = sizeof s; if (!getsockname(A, (void *)&s, &l) && s.ss_family == AF_INET) st = 1; /* how many datagrams a queue holds */ if (st && t && r > 0) r = 1; e = res(o, r); sprintf(e, " %s", t ? st ? "some~" : "some" : "none"); filled[a[0]] = t;
    } else if (IS("drain")) { // slot other: all that lies there; is it what `fill` put in?
        long t = 0; while ((r = recv(A, buf, sizeof buf, MSG_DONTWAIT)) > 0) t += r; e = res(o, r); if (a[1] >= 0 && filled[a[1]]) { sprintf(e, " %s", t == filled[a[1]] ? "all" : "other"); filled[a[1]] = 0; } else sprintf(e, " %ld", t);
    } else if (IS("poll")) { struct pollfd p = {A, a[1]}; r = poll(&p, 1, a[2] > 0 ? a[2] * slow : a[2]); e = res(o, r); sprintf(e, " %x", p.revents); }
    else if (IS("ep")) { // operation slot events
        if (ep < 0) ep = epoll_create1(0); int B = fd[a[1]]; struct epoll_event v = {a[2], {.u32 = a[1]}}; res(o, epoll_ctl(ep, a[0], B, &v));
    } else if (IS("epwait")) { struct epoll_event v[16]; if (ep < 0) ep = epoll_create1(0); r = epoll_wait(ep, v, 16, a[0] > 0 ? a[0] * slow : a[0]); e = res(o, r); for (int s = 0; s < N; s++) for (int i = 0; i < r; i++) if (v[i].data.u32 == s) e += sprintf(e, " %d:%x", s, v[i].events); }
    else if (IS("set")) { int x = OPT[a[1]][0] == 6 ? 1 : a[2]; if (OPT[a[1]][1] == TCP_CORK && OPT[a[1]][0] == 6) a[1] = 15; res(o, setsockopt(A, OPT[a[1]][0], OPT[a[1]][1], &x, 4)); }
    else if (IS("get")) { int x = 0; l = 4; r = getsockopt(A, OPT[a[1]][0], OPT[a[1]][1], &x, &l); e = res(o, r); if (!r) sprintf(e, " %d/%d", x, l); }
    else if (IS("linger")) { struct linger x = {a[1], a[2]}; res(o, setsockopt(A, 1, SO_LINGER, &x, sizeof x)); }
    else if (IS("name")) { l = sizeof s; r = (a[1] ? getpeername : getsockname)(A, (void *)&s, &l); e = res(o, r); if (!r) { *e++ = ' '; name(e, &s, l); } }
    else if (IS("inq")) { int x = -1; r = ioctl(A, FIONREAD, &x); e = res(o, r); sprintf(e, " %d", x); }
    else if (IS("nb")) res(o, ioctl(A, FIONBIO, &a[1]));
    else if (IS("unlink")) { char p[32]; sprintf(p, DIR_ "%d", a[1] % 3); res(o, unlink(p)); }
    else strcpy(o, "UNKNOWN");
}
static char bgop[32], bgout[4096]; static int bga[8], bgon, bgfd = -1; static volatile int bgdone; static pthread_t bgt;
static void *bgmain(void *x) { sigset_t m; sigemptyset(&m); sigaddset(&m, SIGALRM); pthread_sigmask(SIG_BLOCK, &m, 0); run(bgout, bgop, bga, 8); bgdone = 1; return 0; }
// While a thread waits without a limit, the main thread's own calls on that socket have none either: they are interrupted.
static void tick(int ms) { struct itimerval t = {{0, ms * 1000 * slow}, {0, ms * 1000 * slow}}; setitimer(ITIMER_REAL, &t, 0); }
static void join(char *o) {
    if (!bgon) { strcpy(o, "-"); return; } tick(0); for (int i = 0; i < 60 * slow && !bgdone; i++) usleep(500);
    if (bgdone) sprintf(o, "back: %s", bgout); else strcpy(o, "asleep");
    while (!bgdone) { pthread_kill(bgt, SIGUSR1); usleep(200); } pthread_join(bgt, 0); bgon = 0; if (bgfd >= 0) { timeo(bgfd, 4); close(bgfd); } bgfd = -1;
}
static void polls(char *o) {
    struct pollfd p[N]; int at[N], n = 0; for (int i = 0; i < N; i++) if (fd[i] >= 0) { p[n].fd = fd[i]; p[n].events = POLLIN | POLLOUT | POLLPRI | POLLRDHUP; at[n++] = i; }
    if (n) poll(p, n, 0); for (int i = 0; i < n; i++) o += sprintf(o, " %d:%x", at[i], p[i].revents);
}
int main(int n, char **v) {
    FILE *f = fopen(v[1], "r"); static char line[256], w[32], out[8192], pl[512]; long seq = 0; int first = 1, late = n > 2 && !strcmp(v[2], "late"); if (!f) { perror(v[1]); return 1; } if (n > 2 && atoi(v[2]) > 0) slow = atoi(v[2]);
    signal(SIGPIPE, onpipe); struct sigaction sa = {0}; sa.sa_handler = nop; sigaction(SIGUSR1, &sa, 0); sigaction(SIGALRM, &sa, 0); setvbuf(stdout, malloc(1 << 16), _IOFBF, 1 << 16); for (int i = 0; i < N; i++) fd[i] = -1;
    while (fgets(line, sizeof line, f)) {
        if (*line == '#') { seq = atol(line + 1); continue; }
        if (first) { base = 2000 + seq % 9000 * 3; neph = 0; ctr = 0; pipes = 0; memset(filled, 0, sizeof filled); printf("#%ld\n", seq); first = 0; }
        if (*line == '.') { join(out); for (int i = 0; i < N; i++) if (fd[i] >= 0) { struct linger x = {1, 0}; setsockopt(fd[i], 1, SO_LINGER, &x, sizeof x); close(fd[i]); fd[i] = -1; } if (ep >= 0) close(ep); ep = -1; for (int i = 0; i < 3; i++) { sprintf(w, DIR_ "%d", i); unlink(w); } first = 1; if (n > 2) fflush(stdout); continue; }
        int a[8] = {0}, k = 0, bg = !strncmp(line, "bg ", 3); a[4] = -1; char *p = line + (bg ? 3 : 0), *q; sscanf(p, "%31s", w); p += strlen(w); while (k < 8 && (a[k] = strtol(p, &q, 0), q != p)) p = q, k++; if (k <= 4) a[4] = -1;
        int was = pipes; line[strcspn(line, "\n")] = 0;
        if (bg) { join(out); strcpy(bgop, w); memcpy(bga, a, sizeof a); bgdone = 0; int x = a[0] >= 0 && a[0] < N ? fd[a[0]] : -1; if (x >= 0 && strcmp(w, "epwait")) { bgfd = dup(x); timeo(x, 0); int z = 0; ioctl(x, FIONBIO, &z); } bgon = 1; pthread_create(&bgt, 0, bgmain, 0); usleep(3000 * slow); tick(40); strcpy(out, bgdone ? "at once" : "waits"); }
        else if (!strcmp(w, "join")) join(out); else run(out, w, a, k);
        if (late && bgon && !bg) usleep(3000);
        polls(pl); printf("%s -> %s%s |%s\n", line, out, pipes != was ? " SIGPIPE" : "", pl);
    }
    return 0;
}
