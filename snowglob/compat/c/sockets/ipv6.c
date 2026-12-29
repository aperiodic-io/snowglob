// TCP over ::1, and an IPv4 client of a dual-stack IPv6 listener
#include "t.h"
#include <arpa/inet.h>
#include <netinet/in.h>
#include <sys/socket.h>
int main(void) {
    char b[64] = {0}; struct sockaddr_in a = {.sin_family = AF_INET, .sin_addr.s_addr = htonl(INADDR_LOOPBACK)}; socklen_t l; int c;
    struct sockaddr_in6 z = {.sin6_family = AF_INET6, .sin6_addr = IN6ADDR_ANY_INIT}, y; int L = MUST(socket(AF_INET6, SOCK_STREAM, 0)); R(bind(L, (void *)&z, sizeof z)); R(listen(L, 4)); l = sizeof z; getsockname(L, (void *)&z, &l); z.sin6_addr = in6addr_loopback; c = MUST(socket(AF_INET6, SOCK_STREAM, 0)); R(connect(c, (void *)&z, sizeof z)); l = sizeof y; int n = MUST(accept(L, (void *)&y, &l)); out("%s\n", inet_ntop(AF_INET6, &y.sin6_addr, b, sizeof b)); R(write(n, "six", 3)); memset(b, 0, 64); R(read(c, b, 64)); out("%s\n", b); a.sin_port = z.sin6_port; c = MUST(socket(AF_INET, SOCK_STREAM, 0)); R(connect(c, (void *)&a, sizeof a)); l = sizeof y; n = MUST(accept(L, (void *)&y, &l)); out("%s\n", inet_ntop(AF_INET6, &y.sin6_addr, b, sizeof b));
    return 0;
}
