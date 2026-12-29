// Every socket option of SOL_SOCKET, IP, IPv6, TCP and UDP: what it says at first, what it takes, what it says then. The same program natively and in snowglob; lines that differ are answers that differ.
#include <errno.h>
#include <netinet/in.h>
#include <stdio.h>
#include <string.h>
#include <stdlib.h>
#include <sys/socket.h>
#include <unistd.h>
static void show(int r, unsigned char *b, socklen_t l) {
    if (r) { printf("E%d", errno); return; }
    printf("%d:", l); int z = 1; for (unsigned i = 0; i < l; i++) z &= !b[i];
    if (l == 4) printf("%d", *(int *)b); else if (z) printf("zero"); else for (unsigned i = 0; i < l && i < 24; i++) printf("%02x", b[i]);
}
static int mk(int k) {
    int s = k == 0 ? socket(AF_INET, SOCK_STREAM, 0) : k == 1 ? socket(AF_INET, SOCK_DGRAM, 0) : k == 2 ? socket(AF_UNIX, SOCK_STREAM, 0) : k == 3 ? socket(AF_UNIX, SOCK_DGRAM, 0) : socket(AF_INET6, k == 4 ? SOCK_STREAM : SOCK_DGRAM, 0);
    return s;
}
int main(int n, char **a) {
    static const char *kinds[] = {"tcp", "udp", "unix", "unixd", "tcp6", "udp6"}; static const int levels[] = {1, 0, 41, 6, 17, 136, 255, 300, -1};
    static const int vals[] = {0, 1, 2, 77, 5000, -1}; int only = n > 1 ? atoi(a[1]) : -1;
    for (int k = only < 0 ? 0 : only; k < (only < 0 ? 4 : only + 1); k++) for (unsigned l = 0; l < sizeof levels / 4; l++) for (int o = 0; o < 110; o++) {
        int s = mk(k); unsigned char b[256]; memset(b, 0xaa, 256); socklen_t len = 256; if (s < 0) return 1;
        printf("%s %d %d: ", kinds[k], levels[l], o); int r = getsockopt(s, levels[l], o, b, &len); show(r, b, len); close(s);
        for (int v = 0; v < 6; v++) { s = mk(k); r = setsockopt(s, levels[l], o, &vals[v], 4); if (r) printf(" %d=E%d", vals[v], errno); else { memset(b, 0xaa, 256); len = 256; r = getsockopt(s, levels[l], o, b, &len); printf(" %d>", vals[v]); show(r, b, len); } close(s); }
        s = mk(k); r = setsockopt(s, levels[l], o, &vals[1], 1); printf(" short=%d", r ? errno : 0); r = setsockopt(s, levels[l], o, 0, 4); printf(" null=%d", r ? errno : 0); r = setsockopt(s, levels[l], o, 0, 0); printf(" none=%d", r ? errno : 0);
        len = 1; memset(b, 0xaa, 256); r = getsockopt(s, levels[l], o, b, &len); printf(" get1=%d/%d", r ? errno : 0, r ? 0 : len); len = -1; r = getsockopt(s, levels[l], o, b, &len); printf(" get-1=%d\n", r ? errno : 0); close(s);
    }
}
