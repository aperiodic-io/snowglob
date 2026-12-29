// unix datagram and seqpacket sockets keep message boundaries; truncation, addresses, sendmmsg-free
#include "t.h"
#include <sys/socket.h>
#include <sys/un.h>
int main(void) {
    int s[2]; char b[64] = {0}; MUST(socketpair(AF_UNIX, SOCK_DGRAM, 0, s)); R(write(s[0], "one", 3)); R(write(s[0], "", 0)); R(write(s[0], "three", 5)); R(read(s[1], b, 64)); R(read(s[1], b, 64)); R(recv(s[1], b, 2, MSG_TRUNC)); R(recv(s[1], b, 2, MSG_DONTWAIT)); struct iovec v = {b, 2}; struct msghdr m = {.msg_iov = &v, .msg_iovlen = 1}; write(s[0], "long", 4); R(recvmsg(s[1], &m, 0)); OK(m.msg_flags & MSG_TRUNC); close(s[0]); R(write(s[1], "x", 1));
    MUST(socketpair(AF_UNIX, SOCK_SEQPACKET, 0, s)); write(s[0], "ab", 2); write(s[0], "cde", 3); R(read(s[1], b, 64)); R(read(s[1], b, 64)); close(s[0]); R(read(s[1], b, 64));
    struct sockaddr_un a = {.sun_family = AF_UNIX, .sun_path = "a"}, c = {.sun_family = AF_UNIX, .sun_path = "c"}, g; socklen_t l = sizeof g; int x = MUST(socket(AF_UNIX, SOCK_DGRAM, 0)), y = MUST(socket(AF_UNIX, SOCK_DGRAM, 0)); R(sendto(y, "m", 1, 0, (void *)&a, sizeof a)); MUST(bind(x, (void *)&a, sizeof a)); R(sendto(y, "m", 1, 0, (void *)&a, sizeof a)); R(recvfrom(x, b, 64, 0, (void *)&g, &l)); R(l); MUST(bind(y, (void *)&c, sizeof c)); R(sendto(y, "mn", 2, 0, (void *)&a, sizeof a)); l = sizeof g; R(recvfrom(x, b, 64, 0, (void *)&g, &l)); out("from %s\n", g.sun_path); R(connect(y, (void *)&a, sizeof a)); R(send(y, "p", 1, 0)); R(send(x, "p", 1, 0)); R(listen(x, 1));
    int t = SOCK_RAW; l = sizeof t; R(getsockopt(x, SOL_SOCKET, SO_TYPE, &t, &l)); OK(t == SOCK_DGRAM);
    return 0;
}
