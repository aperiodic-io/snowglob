// Socket buffers set as large as may be, on 64 AF_UNIX streams and 32 TCP connections, each filled while nobody reads: how many bytes
// are held at once. Checked by `large_socket_buffers_are_memory` (abi.rs): what a machine holds for it is counted against its memory.
// Prints "full N" (kB held), then waits a second for the host to look, then ends.
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <limits.h>
#include <netinet/in.h>
#include <stdio.h>
#include <sys/socket.h>
#include <unistd.h>
static long fill(int s) {
    static char b[65536];
    long n = 0, r;
    while ((r = send(s, b, sizeof b, MSG_DONTWAIT)) > 0) n += r;
    return n;
}
int main(void) {
    int big = INT_MAX, l = socket(AF_INET, SOCK_STREAM, 0);
    struct sockaddr_in a = {AF_INET, 0, {htonl(INADDR_LOOPBACK)}};
    socklen_t al = sizeof a;
    if (l < 0 || bind(l, (void *)&a, al) || listen(l, 64) || getsockname(l, (void *)&a, &al)) { printf("no listener %d\n", errno); return 1; }
    long held = 0;
    for (int i = 0; i < 96; i++) {
        int sv[2];
        if (i < 64) {
            if (socketpair(AF_UNIX, SOCK_STREAM, 0, sv)) { printf("no pair %d\n", errno); return 1; }
        } else {
            sv[0] = socket(AF_INET, SOCK_STREAM, 0);
            if (sv[0] < 0 || connect(sv[0], (void *)&a, al) || (sv[1] = accept(l, 0, 0)) < 0) { printf("no connection %d\n", errno); return 1; }
            setsockopt(sv[1], SOL_SOCKET, SO_RCVBUF, &big, sizeof big);
        }
        setsockopt(sv[0], SOL_SOCKET, SO_SNDBUF, &big, sizeof big);
        held += fill(sv[0]);
    }
    printf("full %ld\n", held >> 10);
    fflush(stdout);
    sleep(1);
    return 0;
}
