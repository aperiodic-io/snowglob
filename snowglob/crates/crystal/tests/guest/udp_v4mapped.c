// getaddrinfo with AI_PASSIVE on an AF_UNSPEC hint, as python3 -m http.server does.
// It creates AF_INET6 UDP sockets, connects them to learn the source address, and aborts if the
// address is not v4-mapped. Issue #172.
#define _GNU_SOURCE
#include <errno.h>
#include <netdb.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <netinet/in.h>
#include <arpa/inet.h>
#include <unistd.h>
static const char *r(int x) { return x ? strerrorname_np(errno) : "yes"; }
int main(void) {
    struct addrinfo hints = {0}, *res = NULL;
    hints.ai_family = AF_UNSPEC;
    hints.ai_socktype = SOCK_STREAM;
    hints.ai_flags = AI_PASSIVE;
    int e = getaddrinfo(NULL, "8000", &hints, &res);
    printf("getaddrinfo: %s\n", e ? gai_strerror(e) : "yes");
    if (e) return 1;
    int n = 0;
    for (struct addrinfo *a = res; a; a = a->ai_next) {
        char host[NI_MAXHOST];
        int g = getnameinfo(a->ai_addr, a->ai_addrlen, host, sizeof host, NULL, 0, NI_NUMERICHOST);
        printf("  family=%d %s %s\n", a->ai_family, r(g), g ? "" : host);
        n++;
    }
    printf("addresses: %d\n", n);
    freeaddrinfo(res);

    /* What getaddrinfo does internally to learn a source address: a UDP socket, connect, getsockname. */
    int fd = socket(AF_INET6, SOCK_DGRAM, 0);
    struct sockaddr_in d4 = {0};
    d4.sin_family = AF_INET;
    d4.sin_port = htons(53);
    inet_pton(AF_INET, "127.0.0.1", &d4.sin_addr);
    int c = connect(fd, (struct sockaddr *)&d4, sizeof d4);
    struct sockaddr_in6 l6;
    socklen_t sl = sizeof l6;
    int g = getsockname(fd, (struct sockaddr *)&l6, &sl);
    char addr[INET6_ADDRSTRLEN];
    inet_ntop(AF_INET6, &l6.sin6_addr, addr, sizeof addr);
    int mapped = IN6_IS_ADDR_V4MAPPED(&l6.sin6_addr);
    printf("udp connect %s getsockname %s addr=%s v4mapped=%d\n", r(c), r(g), addr, mapped);
    struct sockaddr u = {0};
    u.sa_family = AF_UNSPEC;
    int c2 = connect(fd, &u, sizeof u);
    sl = sizeof l6;
    g = getsockname(fd, (struct sockaddr *)&l6, &sl);
    inet_ntop(AF_INET6, &l6.sin6_addr, addr, sizeof addr);
    printf("after AF_UNSPEC %s getsockname %s addr=%s port=%d\n", r(c2), r(g), addr, ntohs(l6.sin6_port));
    close(fd);
    return 0;
}
