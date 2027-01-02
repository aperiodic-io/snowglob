// recvmsg of descriptors into a control buffer that can't be written, or only in part: as Linux's `scm_detach_fds`, a descriptor
// becomes the receiver's only where its number could be written, the message is received all the same, MSG_CTRUNC says that
// some were lost, and msg_controllen counts only what was written. Credentials that can't be written whole leave their place to
// the descriptors.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/uio.h>
#include <unistd.h>
static int open_files(void) {
    int n = 0;
    for (int i = 0; i < 256; i++) n += fcntl(i, F_GETFD) >= 0;
    return n;
}
static void send_files(int s, int k) {
    int fds[8];
    for (int i = 0; i < k; i++) fds[i] = 0;
    char c[CMSG_SPACE(sizeof fds)];
    memset(c, 0, sizeof c);
    struct iovec v = {"x", 1};
    struct msghdr h = {.msg_iov = &v, .msg_iovlen = 1, .msg_control = c, .msg_controllen = CMSG_SPACE(k * sizeof(int))};
    struct cmsghdr *m = CMSG_FIRSTHDR(&h);
    m->cmsg_level = SOL_SOCKET;
    m->cmsg_type = SCM_RIGHTS;
    m->cmsg_len = CMSG_LEN(k * sizeof(int));
    memcpy(CMSG_DATA(m), fds, k * sizeof(int));
    sendmsg(s, &h, 0);
}
static void receive(const char *what, int s, void *ctl, size_t room) {
    int before = open_files();
    char b[4];
    struct iovec v = {b, 4};
    struct msghdr h = {.msg_iov = &v, .msg_iovlen = 1, .msg_control = ctl, .msg_controllen = room};
    long n = recvmsg(s, &h, MSG_DONTWAIT);
    printf("%s: %ld %d controllen %zu truncated %d new files %d", what, n, n < 0 ? errno : 0, h.msg_controllen,
           !!(h.msg_flags & MSG_CTRUNC), open_files() - before);
    if (n > 0 && h.msg_controllen >= sizeof(struct cmsghdr)) {
        struct cmsghdr *m = CMSG_FIRSTHDR(&h);
        printf(" cmsg_len %zu type %d", m->cmsg_len, m->cmsg_type);
    }
    printf("\n");
}
int main(void) {
    int s[2];
    socketpair(AF_UNIX, SOCK_DGRAM, 0, s);
    char *m = mmap(0, 8192, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    mprotect(m + 4096, 4096, PROT_NONE);
    send_files(s[1], 2);
    receive("no place at all", s[0], (void *)1, 100);
    // Room for the header and one number before the page that can't be written.
    send_files(s[1], 5);
    receive("one number fits", s[0], m + 4096 - 20, 40);
    send_files(s[1], 5);
    receive("the header doesn't fit", s[0], m + 4096 - 8, 40);
    send_files(s[1], 2);
    receive("all fit", s[0], m, 40);
    // With the sender's credentials first: where they can't be written whole, the descriptors take their place, as on Linux.
    int on = 1;
    setsockopt(s[0], SOL_SOCKET, SO_PASSCRED, &on, sizeof on);
    int ends[] = {16, 20, 24, 28, 36, 52, 56};
    for (int i = 0; i < 7; i++) {
        char what[64];
        snprintf(what, sizeof what, "credentials, %d bytes to write", ends[i]);
        send_files(s[1], 3);
        receive(what, s[0], m + 4096 - ends[i], 72);
    }
    return 0;
}
