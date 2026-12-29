// A descriptor sent over a UNIX stream is handed out once. A read that stops short of it (here: the buffer ends in memory
// that can't be written) must not give it, and closing what was received must not take the file from somebody else.
// Compared with Linux by `rights_are_handed_out_once` (abi.rs). snowglob gave it twice, and the second close freed the file
// under the first: the next open took its place.
#define _GNU_SOURCE
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <unistd.h>
static int got(struct msghdr *m) { struct cmsghdr *c = CMSG_FIRSTHDR(m); int f = -1; if (c && c->cmsg_type == SCM_RIGHTS) memcpy(&f, CMSG_DATA(c), 4); return f; }
static long take(int s, void *a, int an, void *b, int bn, int *fd) {
    char ctl[CMSG_SPACE(4)]; struct iovec v[2] = {{a, an}, {b, bn}}; struct msghdr m = {.msg_iov = v, .msg_iovlen = 2, .msg_control = ctl, .msg_controllen = sizeof ctl};
    long n = recvmsg(s, &m, MSG_DONTWAIT); *fd = n < 0 ? -1 : got(&m); return n;
}
static void put(const char *p, const char *t) { int f = open(p, O_WRONLY | O_CREAT | O_TRUNC, 0600); write(f, t, strlen(t)); close(f); }
// `first` bytes lie in front of the descriptor, and the buffer has room for `room` before the memory that can't be written.
static void once(int first, int room) {
    static char out[40000], in[40000];
    int sv[2]; socketpair(AF_UNIX, SOCK_STREAM, 0, sv); put("/tmp/rt.a", "A"); put("/tmp/rt.b", "B");
    int a = open("/tmp/rt.a", O_RDONLY);
    send(sv[0], out, first, 0);
    char ctl[CMSG_SPACE(4)] = {0}, d = 'd'; struct iovec v = {&d, 1}; struct msghdr m = {.msg_iov = &v, .msg_iovlen = 1, .msg_control = ctl, .msg_controllen = sizeof ctl};
    struct cmsghdr *c = CMSG_FIRSTHDR(&m); c->cmsg_level = SOL_SOCKET; c->cmsg_type = SCM_RIGHTS; c->cmsg_len = CMSG_LEN(4); memcpy(CMSG_DATA(c), &a, 4);
    sendmsg(sv[0], &m, 0); close(a);
    char *bad = mmap(0, 8192, PROT_NONE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0); int f[8], n = 0, fd;
    long r = take(sv[1], in, room, bad, 8192, &fd);
    printf("%s %d bytes in front: no descriptor before its byte\n", fd < 0 && r <= room ? "ok" : "NO", first); if (fd >= 0) f[n++] = fd;
    for (int i = 0; i < 4; i++) { take(sv[1], in, sizeof in, in, 0, &fd); if (fd >= 0) f[n++] = fd; }
    printf("%s %d descriptor\n", n == 1 ? "ok" : "NO", n);
    for (int i = 1; i < n; i++) close(f[i]);
    int b = open("/tmp/rt.b", O_RDONLY); char x = '?'; pread(f[0], &x, 1, 0); (void)b;
    printf("%s it reads %c\n", x == 'A' ? "ok" : "NO", x);
    unlink("/tmp/rt.a"); unlink("/tmp/rt.b"); close(b); close(f[0]); close(sv[0]); close(sv[1]);
}
int main(void) {
    once(3, 2);
    // A stream is moved in pieces: here the first one is read whole, and the read stops in the second.
    once(39000, 38000);
    return 0;
}
