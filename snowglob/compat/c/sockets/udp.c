// UDP over loopback, connected UDP, refusal reported on the next send
#include "t.h"
#include <arpa/inet.h>
#include <netinet/in.h>
#include <sys/socket.h>
int main(void) {
    char b[64] = {0}; struct sockaddr_in a = {.sin_family = AF_INET, .sin_addr.s_addr = htonl(INADDR_LOOPBACK)}, g; socklen_t l = sizeof a; int s = MUST(socket(AF_INET, SOCK_DGRAM, 0)), c = MUST(socket(AF_INET, SOCK_DGRAM, 0)); MUST(bind(s, (void *)&a, sizeof a)); MUST(getsockname(s, (void *)&a, &l)); R(sendto(c, "hello", 5, 0, (void *)&a, sizeof a)); R(sendto(c, "", 0, 0, (void *)&a, sizeof a)); l = sizeof g; R(recvfrom(s, b, 64, 0, (void *)&g, &l)); R(recv(s, b, 64, 0)); R(sendto(s, "re", 2, 0, (void *)&g, l)); R(recv(c, b, 64, 0)); R(connect(c, (void *)&a, sizeof a)); R(send(c, "conn", 4, 0)); R(recv(s, b, 64, MSG_DONTWAIT)); R(recv(s, b, 64, MSG_DONTWAIT)); close(s); R(send(c, "x", 1, 0)); ms(20); R(send(c, "x", 1, 0)); static char big[70000]; R(send(c, big, 70000, 0));
    return 0;
}
