// keep: fills sockets with all that they can hold (error queue, a datagram being put together, times and addresses, descriptors, credentials, a shared port, a count of drops, membership in a group), says "ready",
// waits for /tmp/go, and looks whether all is still there. For copies and for machines that were stored in between: pk stored .
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <linux/errqueue.h>
#include <netinet/udp.h>
#include <poll.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <time.h>
#include <unistd.h>
#include <fcntl.h>
#define T(x) do { if (!(x)) { printf("WRONG line %d: %s (%s)\n", __LINE__, #x, strerror(errno)); bad = 1; } } while (0)
static int bad; static char b[70000], c[900]; static struct sockaddr_in f; static struct iovec v = {b, sizeof b}; static struct msghdr m;
static struct sockaddr_in in(const char *ip, int port) { struct sockaddr_in a = {AF_INET, htons(port), {inet_addr(ip)}}; return a; }
static int opt(int s, int l, int o, int x) { return setsockopt(s, l, o, &x, 4); }
static int mk(int port, int share) { int s = socket(2, 2, 0); struct sockaddr_in a = in("0.0.0.0", port); if (share) opt(s, 1, SO_REUSEPORT, 1); return bind(s, (void *)&a, sizeof a) ? -1 : s; }
static long get(int s, int fl) { m = (struct msghdr){&f, sizeof f, &v, 1, c, sizeof c}; memset(b, 0, 100); return recvmsg(s, &m, fl | MSG_DONTWAIT); }
static void *find(int l, int t) { for (struct cmsghdr *h = CMSG_FIRSTHDR(&m); h; h = CMSG_NXTHDR(&m, h)) if (h->cmsg_level == l && h->cmsg_type == t) return CMSG_DATA(h); return 0; }
int main(int argc, char **argv) {
    if (argc > 1) return creat("/tmp/go", 0600) < 0;
    int u = mk(7000, 0), s = socket(2, 2, 0), e = socket(2, 2, 0), r1 = mk(7001, 1), r2 = mk(7001, 1), d = mk(7002, 0); struct sockaddr_in to = in("127.0.0.7", 7000), no = in("127.0.0.1", 7999), sm = in("127.0.0.1", 7002);
    opt(u, 0, IP_PKTINFO, 1); opt(u, 1, SO_TIMESTAMPNS, 1); opt(u, 17, UDP_GRO, 1); opt(s, 0, IP_TTL, 9); opt(s, 17, UDP_SEGMENT, 1000); opt(e, 0, IP_RECVERR, 1); opt(d, 1, SO_RXQ_OVFL, 1); opt(d, 1, SO_RCVBUF, 1);
    memset(b, 'a', 2500); T(sendto(s, b, 2500, 0, (void *)&to, sizeof to) == 2500); opt(s, 17, UDP_SEGMENT, 0); struct timespec t0, *t; clock_gettime(CLOCK_REALTIME, &t0);
    T(sendto(s, "half", 4, MSG_MORE, (void *)&to, sizeof to) == 4); T(sendto(e, "lost", 4, 0, (void *)&no, sizeof no) == 4);
    int z = socket(2, 2, 0); for (int i = 0; i < 40; i++) sendto(z, b, 300, 0, (void *)&sm, sizeof sm);
    int p[2], q[2], pi[2], g[2]; T(!socketpair(1, SOCK_STREAM, 0, p) && !socketpair(1, SOCK_DGRAM, 0, q) && !pipe(pi)); opt(p[1], 1, SO_PASSCRED, 1); T(write(p[0], "one", 3) == 3);
    struct iovec w = {"two", 3}; char cc[CMSG_SPACE(4)] = {0}; struct msghdr x = {0, 0, &w, 1, cc, sizeof cc}; struct cmsghdr *h = CMSG_FIRSTHDR(&x); h->cmsg_level = 1; h->cmsg_type = SCM_RIGHTS; h->cmsg_len = CMSG_LEN(4); memcpy(CMSG_DATA(h), &pi[1], 4); T(sendmsg(p[0], &x, 0) == 3); close(pi[1]);
    int n = 0; while (send(q[0], b, 5000, MSG_DONTWAIT) == 5000) n++; T(n > 0 && errno == EAGAIN); long ck, ck2; socklen_t l = 8; getsockopt(u, 1, SO_COOKIE, &ck, &l);
    int j = mk(7003, 0), k = mk(7004, 0); struct sockaddr_in gj = in("224.2.2.3", 7003), gk = in("224.2.2.3", 7004); struct ip_mreqn mr = {gj.sin_addr, {0}, 2}; opt(j, 0, IP_PKTINFO, 1); opt(k, 0, IP_MULTICAST_ALL, 0); opt(j, 0, IP_MULTICAST_ALL, 0); T(!setsockopt(j, 0, IP_ADD_MEMBERSHIP, &mr, sizeof mr));
    mr.imr_ifindex = 1; T(!setsockopt(k, 0, IP_ADD_MEMBERSHIP, &mr, sizeof mr)); T(sendto(z, "before", 6, 0, (void *)&gj, sizeof gj) == 6);
    puts("ready"); fflush(stdout); while (access("/tmp/go", F_OK)) usleep(20000);
    T(get(u, 0) == 2500 && b[2499] == 'a'); T(find(17, UDP_GRO) && *(int *)find(17, UDP_GRO) == 1000); struct in_pktinfo *i = find(0, IP_PKTINFO); T(i && i->ipi_addr.s_addr == to.sin_addr.s_addr); t = find(1, SO_TIMESTAMPNS); T(t && labs(t->tv_sec - t0.tv_sec) < 2);
    opt(s, 17, UDP_CORK, 0); T(sendto(s, "+end", 4, 0, (void *)&to, sizeof to) == 4); T(get(u, 0) >= 4 && !memcmp(b, "half", 4)); l = 8; getsockopt(u, 1, SO_COOKIE, &ck2, &l); T(ck == ck2);
    T(get(e, MSG_ERRQUEUE) == 4 && !memcmp(b, "lost", 4)); struct sock_extended_err *ee = find(0, IP_RECVERR); T(ee && ee->ee_errno == ECONNREFUSED && f.sin_port == no.sin_port);
    n = 0; while (get(d, 0) == 300) n++; T(n > 0 && n < 40); int lost = 40 - n; T(sendto(z, b, 9, 0, (void *)&sm, sizeof sm) == 9 && get(d, 0) == 9 && find(1, SO_RXQ_OVFL) && *(int *)find(1, SO_RXQ_OVFL) == lost);
    T(get(p[1], 0) == 6 && !memcmp(b, "onetwo", 6)); int *fd = find(1, SCM_RIGHTS); T(fd && write(*fd, "x", 1) == 1 && read(pi[0], b, 1) == 1); struct ucred *cr = find(1, SCM_CREDENTIALS); T(cr && cr->pid == getpid());
    struct pollfd pf = {q[0], POLLOUT}; T(poll(&pf, 1, 0) == 0); while (recv(q[1], b, 5000, MSG_DONTWAIT) == 5000); T(poll(&pf, 1, 0) == 1);
    int third = socket(2, 2, 0), without = socket(2, 2, 0); struct sockaddr_in a = in("0.0.0.0", 7001); opt(third, 1, SO_REUSEPORT, 1); T(!bind(third, (void *)&a, sizeof a)); T(bind(without, (void *)&a, sizeof a) && errno == EADDRINUSE);
    T(get(j, 0) == 6 && !memcmp(b, "before", 6)); i = find(0, IP_PKTINFO); T(i && i->ipi_ifindex == 2 && i->ipi_addr.s_addr == gj.sin_addr.s_addr); T(sendto(z, "after", 5, 0, (void *)&gj, sizeof gj) == 5 && get(j, 0) == 5); T(sendto(z, "after", 5, 0, (void *)&gk, sizeof gk) == 5 && get(k, 0) < 0);
    if (!bad) puts("ok all is there"); return bad;
}
