// speed [N [KIND]]: sockets between two processes. For each kind: p50 and p99 of N round trips of 64 bytes in ns, and MB/s in one direction; the bytes are checked.
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
static long now() { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec * 1000000000L + t.tv_nsec; }
static int cmp(const void *a, const void *b) { long x = *(long *)a, y = *(long *)b; return x < y ? -1 : x > y; }
#define DIE(x) do { if (x) { printf("WRONG %s %d\n", #x, __LINE__); exit(1); } } while (0)
static void make(int k, int *p) { // 0 TCP, 1 UDP, 2 unix stream, 3 unix datagrams, 4 seqpacket
    if (k >= 2) { DIE(socketpair(AF_UNIX, k == 2 ? SOCK_STREAM : k == 3 ? SOCK_DGRAM : SOCK_SEQPACKET, 0, p)); return; }
    struct sockaddr_in a = {AF_INET, 0, {htonl(INADDR_LOOPBACK)}}, b = a; socklen_t l = sizeof a; int s = socket(AF_INET, k ? SOCK_DGRAM : SOCK_STREAM, 0); DIE(bind(s, (void *)&a, l)); getsockname(s, (void *)&a, &l); p[0] = socket(AF_INET, k ? SOCK_DGRAM : SOCK_STREAM, 0);
    if (k) { DIE(bind(p[0], (void *)&b, l)); getsockname(p[0], (void *)&b, &l); DIE(connect(p[0], (void *)&a, l) || connect(s, (void *)&b, l)); p[1] = s; }
    else { DIE(listen(s, 1)); DIE(connect(p[0], (void *)&a, l)); p[1] = accept(s, 0, 0); close(s); int one = 1; setsockopt(p[0], 6, 1, &one, 4); setsockopt(p[1], 6, 1, &one, 4); }
}
int main(int n, char **v) {
    static const char *name[] = {"tcp", "udp", "unix", "unixdgram", "seqpacket"}; int N = n > 1 ? atoi(v[1]) : 20000; long *t = malloc(N * 8); static char b[65536], c[65536];
    for (int k = 0; k < 5; k++) {
        if (n > 2 && strcmp(v[2], name[k])) continue;
        int p[2]; make(k, p); if (!fork()) { close(p[0]); for (int i = 0; i < N; i++) { DIE(recv(p[1], c, 64, MSG_WAITALL) != 64); c[63]++; DIE(send(p[1], c, 64, 0) != 64); } _exit(0); }
        close(p[1]); for (int i = 0; i < N; i++) { long s = now(); memcpy(b, &i, 4); b[63] = i; DIE(send(p[0], b, 64, 0) != 64); DIE(recv(p[0], c, 64, MSG_WAITALL) != 64); t[i] = now() - s; DIE(memcmp(b, c, 63) || c[63] != (char)(i + 1)); }
        int st; wait(&st); DIE(st); close(p[0]); qsort(t, N, 8, cmp); printf("%s rtt %ld %ld\n", name[k], t[N / 2], t[N * 99 / 100]);
        if (k == 1) continue; // packets may be lost
        make(k, p); long total = 200 << 20, sum = 0, want = 0; int unit = k > 2 ? 8192 : 65536; for (int i = 0; i < 65536; i++) b[i] = i * 7;
        if (!fork()) { close(p[0]); for (long g = 0; g < total;) { long r = recv(p[1], c, unit, 0); DIE(r <= 0); DIE(c[0] != (char)(g % unit * 7) || c[r - 1] != (char)((g + r - 1) % unit * 7)); g += r; } _exit(0); }
        close(p[1]); long s = now(); for (long g = 0; g < total; g += unit) for (int o = 0; o < unit;) { long r = send(p[0], b + o, unit - o, 0); DIE(r <= 0); o += r; } wait(&st); DIE(st); close(p[0]); printf("%s mbps %ld 0\n", name[k], total * 1000 / (now() - s));
    }
    puts("ok"); return 0;
}
