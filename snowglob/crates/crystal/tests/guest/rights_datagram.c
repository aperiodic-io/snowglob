// gate (train 4, item 8): a descriptor sent over a UNIX *datagram* with SCM_RIGHTS, received when the data copy faults
// short (the buffer ends in memory that can't be written), is truncated, or is peeked. The datagram is atomic: a real read
// consumes it (and on a fault drops its descriptor, so nothing is leaked or handed twice), a peek leaves it. Compared with
// this host's Linux by `rights_in_datagrams` (abi.rs); the exit leak check (open_files==0) is the backstop for a leaked fd.
#define _GNU_SOURCE
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <unistd.h>
static int got(struct msghdr *m) {
    struct cmsghdr *c = CMSG_FIRSTHDR(m);
    int f = -1;
    if (c && c->cmsg_type == SCM_RIGHTS && c->cmsg_len >= CMSG_LEN(4)) memcpy(&f, CMSG_DATA(c), 4);
    return f;
}
static void put(const char *p, const char *t) { int f = open(p, O_WRONLY | O_CREAT | O_TRUNC, 0600); write(f, t, strlen(t)); close(f); }
// Send one datagram: `bytes` of data and a copy of the descriptor `a`.
static void sendfd(int s, int a, int bytes) {
    static char out[40000];
    char ctl[CMSG_SPACE(4)] = {0};
    struct iovec v = {out, bytes};
    struct msghdr m = {.msg_iov = &v, .msg_iovlen = 1, .msg_control = ctl, .msg_controllen = sizeof ctl};
    struct cmsghdr *c = CMSG_FIRSTHDR(&m);
    c->cmsg_level = SOL_SOCKET; c->cmsg_type = SCM_RIGHTS; c->cmsg_len = CMSG_LEN(4);
    memcpy(CMSG_DATA(c), &a, 4);
    sendmsg(s, &m, 0);
}
// Receive into [a:an][b:bn]; report bytes, whether a descriptor came, and MSG_TRUNC. Any descriptor found is returned to close.
static long recv1(int s, void *a, int an, void *b, int bn, int flags, int *fd, int *trunc) {
    char ctl[CMSG_SPACE(4)] = {0};
    struct iovec v[2] = {{a, an}, {b, bn}};
    struct msghdr m = {.msg_iov = v, .msg_iovlen = 2, .msg_control = ctl, .msg_controllen = sizeof ctl};
    long n = recvmsg(s, &m, flags);
    *fd = got(&m);
    *trunc = !!(m.msg_flags & MSG_TRUNC);
    return n;
}
int main(void) {
    put("/tmp/dg.a", "A");
    char *bad = mmap(0, 8192, PROT_NONE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    static char in[40000];
    int fd, fd2, tr, tr2;
    long r, r2;
    char x;
    // 1) A peek whose data copy faults short: the datagram (100 bytes + fd) stays, so a later real read hands the fd once.
    {
        int sv[2]; socketpair(AF_UNIX, SOCK_DGRAM, 0, sv);
        int a = open("/tmp/dg.a", O_RDONLY); sendfd(sv[0], a, 100); close(a);
        r = recv1(sv[1], in, 2, bad, 8192, MSG_PEEK | MSG_DONTWAIT, &fd, &tr);
        printf("peek-fault: r>=0=%d fd>=0=%d trunc=%d\n", r >= 0, fd >= 0, tr);
        if (fd >= 0) close(fd);
        r2 = recv1(sv[1], in, sizeof in, in, 0, MSG_DONTWAIT, &fd2, &tr2);
        x = '?'; if (fd2 >= 0) pread(fd2, &x, 1, 0);
        printf("then-read: r2=%ld fd>=0=%d reads=%c trunc=%d\n", r2, fd2 >= 0, x, tr2);
        if (fd2 >= 0) close(fd2);
        close(sv[0]); close(sv[1]);
    }
    // 2) A real read whose data copy faults short: the datagram is consumed and its fd dropped, so nothing remains.
    {
        int sv[2]; socketpair(AF_UNIX, SOCK_DGRAM, 0, sv);
        int a = open("/tmp/dg.a", O_RDONLY); sendfd(sv[0], a, 100); close(a);
        r = recv1(sv[1], in, 2, bad, 8192, MSG_DONTWAIT, &fd, &tr);
        printf("read-fault: r>=0=%d fd>=0=%d\n", r >= 0, fd >= 0);
        if (fd >= 0) close(fd);
        r2 = recv1(sv[1], in, sizeof in, in, 0, MSG_DONTWAIT, &fd2, &tr2);
        printf("after: r2>=0=%d fd>=0=%d\n", r2 >= 0, fd2 >= 0);
        if (fd2 >= 0) close(fd2);
        close(sv[0]); close(sv[1]);
    }
    // 3) Truncation without a fault: a small writable buffer, the datagram longer; the fd is still delivered once, MSG_TRUNC set.
    {
        int sv[2]; socketpair(AF_UNIX, SOCK_DGRAM, 0, sv);
        int a = open("/tmp/dg.a", O_RDONLY); sendfd(sv[0], a, 100); close(a);
        r = recv1(sv[1], in, 4, in, 0, MSG_DONTWAIT, &fd, &tr);
        x = '?'; if (fd >= 0) pread(fd, &x, 1, 0);
        printf("trunc: r=%ld fd>=0=%d reads=%c trunc=%d\n", r, fd >= 0, x, tr);
        if (fd >= 0) close(fd);
        close(sv[0]); close(sv[1]);
    }
    unlink("/tmp/dg.a");
    return 0;
}
