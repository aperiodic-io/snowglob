// flood [PROCESSES [pipes]]: as many sockets as one gets, each queue filled to the brim (datagrams, errors, corks, unix datagrams with descriptors), and held. What does our kernel spend? See `pk held`.
// pipes: the same with pipes and System V messages. groups: one datagram for all sockets at once, by multicast.
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <netinet/udp.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/msg.h>
#include <sys/resource.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <unistd.h>
static char b[60000];
int main(int n, char **v) {
    int P = n > 1 ? atoi(v[1]) : 4; struct rlimit r = {1 << 20, 1 << 20}; setrlimit(RLIMIT_NOFILE, &r); int go[2]; pipe(go);
    for (int p = 0; p < P; p++) if (!fork()) {
        long socks = 0, dg = 0, er = 0, ux = 0; int one = 1; struct sockaddr_in no = {AF_INET, htons(9), {htonl(INADDR_LOOPBACK)}};
        if (n > 2 && *v[2] == 'g') {
            struct sockaddr_in a = {AF_INET, htons(7000 + p)}, g = {AF_INET, htons(7000 + p), {inet_addr("224.2.2.3")}}; struct ip_mreq m = {g.sin_addr}; int o = socket(2, 2, 0);
            for (int s; (s = socket(2, 2, 0)) >= 0 && socks < 1000; socks++) { setsockopt(s, 1, SO_REUSEADDR, &one, 4); if (bind(s, (void *)&a, sizeof a)) break; if (!socks) setsockopt(s, 0, IP_ADD_MEMBERSHIP, &m, sizeof m); }
            for (int i = 0; i < 200; i++) dg += sendto(o, b, i % 2 ? 60000 : 4000, 0, (void *)&g, sizeof g) > 0;
            printf("%ld sockets (%s), %ld datagrams to all\n", socks, strerrorname_np(errno), dg); fflush(stdout); write(go[1], "x", 1); pause();
        }
        if (n > 2) {
            long bytes = 0, msgs = 0; int q[2], id; for (; !pipe(q); socks += 2) { fcntl(q[1], F_SETFL, O_NONBLOCK); for (long k; (k = write(q[1], b, 4096)) > 0; ) bytes += k; }
            struct { long t; char b[8192]; } m = {1}; for (; (id = msgget(IPC_PRIVATE, 0600)) >= 0; ) { int k = 0; while (!msgsnd(id, &m, 8000, IPC_NOWAIT)) k++; if (!k) break; msgs += k; }
            printf("%ld ends of pipes, %ld MB, %ld messages (%s)\n", socks, bytes >> 20, msgs, strerrorname_np(errno)); fflush(stdout); write(go[1], "x", 1); pause();
        }
        for (;;) {
            struct sockaddr_in a = {AF_INET, 0, {htonl(INADDR_LOOPBACK)}}; socklen_t l = sizeof a; int s = socket(2, 2, 0), e = socket(2, 2, 0), c = socket(2, 2, 0), q[2]; if (s < 0 || e < 0 || c < 0 || socketpair(1, SOCK_DGRAM, 0, q)) break;
            bind(s, (void *)&a, l); getsockname(s, (void *)&a, &l); for (int i = 0; i < 40; i++) dg += sendto(e, b, 40000, 0, (void *)&a, l) > 0; for (int i = 0; i < 3000 && socks < 40; i++) dg += sendto(e, b, 0, 0, (void *)&a, l) == 0;
            setsockopt(e, 0, IP_RECVERR, &one, 4); for (int i = 0; i < 100; i++) er += sendto(e, b, 600, 0, (void *)&no, l) > 0; setsockopt(c, 17, UDP_CORK, &one, 4); sendto(c, b, 60000, 0, (void *)&a, l);
            while (send(q[0], b, 20000, MSG_DONTWAIT) > 0) ux++; socks += 5;
        }
        printf("%ld sockets (%s), %ld datagrams, %ld errors, %ld unix\n", socks, strerrorname_np(errno), dg, er, ux); fflush(stdout); write(go[1], "x", 1); pause();
    }
    for (int p = 0; p < P; p++) read(go[0], b, 1); puts("full"); fflush(stdout); sleep(1); signal(SIGTERM, SIG_IGN); kill(0, SIGTERM); while (wait(0) > 0); return 0;
}
