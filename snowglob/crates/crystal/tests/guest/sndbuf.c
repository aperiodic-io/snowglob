// What getsockopt says of SO_SNDBUF is what is given: a stream doesn't take more before EAGAIN than about half of it (Linux doubles what
// was set, for its own overhead), before and after a larger one is asked for. A larger one than the default gives more room, up to a
// stated limit charged to the machine's memory. Checked by `a_send_buffer_is_told_as_it_is_given` (abi.rs).
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <sys/socket.h>
#include <unistd.h>
static int fill(int s) {
    static char b[4096];
    int n = 0, r;
    while ((r = send(s, b, sizeof b, MSG_DONTWAIT)) > 0) n += r;
    return n;
}
int main(void) {
    int sv[2];
    if (socketpair(AF_UNIX, SOCK_STREAM, 0, sv)) { printf("no pair %d\n", errno); return 1; }
    int told;
    socklen_t l = sizeof told;
    getsockopt(sv[0], SOL_SOCKET, SO_SNDBUF, &told, &l);
    int wrote = fill(sv[0]);
    printf("told %d, took %d\n", told, wrote);
    int old_told = told, old_wrote = wrote;
    int more = told * 4;
    setsockopt(sv[0], SOL_SOCKET, SO_SNDBUF, &more, sizeof more);
    getsockopt(sv[0], SOL_SOCKET, SO_SNDBUF, &told, &l);
    wrote += fill(sv[0]);
    printf("asked for %d: told %d, took %d\n", more, told, wrote);
    /* A larger buffer must give more room: what is told grows, and more is taken than before. */
    printf("grew %d\n", told > old_told && wrote > old_wrote);
    return 0;
}
