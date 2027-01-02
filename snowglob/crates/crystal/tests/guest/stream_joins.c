// Which messages one read of an AF_UNIX stream joins, as Linux's `unix_stream_read_generic`: a read ends behind a message that
// passed descriptors, with MSG_PEEK as without it, and where the reader has SO_PASSCRED it never joins messages of different
// senders (`unix_skb_scm_eq`); a message that tells no sender is another sender than one that tells who. Found by
// sockets/seq.py with seed 75383950 (issue 336): descriptors sent before accept, then 10 bytes, were read as one.
#define _GNU_SOURCE
#include <stddef.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>
static char buf[4096];
// What: 'p' plain, 'r' with a descriptor, 'c' with credentials asked for by the sender, 'b' both.
static void put(int s, char what, int n) {
    char c[CMSG_SPACE(sizeof(int)) + CMSG_SPACE(sizeof(struct ucred))];
    memset(c, 0, sizeof c);
    struct iovec v = {buf, n};
    struct msghdr h = {.msg_iov = &v, .msg_iovlen = 1};
    struct cmsghdr *m = (void *)c;
    size_t len = 0;
    if (what == 'r' || what == 'b') {
        m->cmsg_level = SOL_SOCKET, m->cmsg_type = SCM_RIGHTS, m->cmsg_len = CMSG_LEN(sizeof(int));
        int f = 0;
        memcpy(CMSG_DATA(m), &f, sizeof f);
        len += CMSG_SPACE(sizeof(int));
        m = (void *)(c + len);
    }
    if (what == 'c' || what == 'b') {
        struct ucred u = {getpid(), getuid(), getgid()};
        m->cmsg_level = SOL_SOCKET, m->cmsg_type = SCM_CREDENTIALS, m->cmsg_len = CMSG_LEN(sizeof u);
        memcpy(CMSG_DATA(m), &u, sizeof u);
        len += CMSG_SPACE(sizeof u);
    }
    if (len) h.msg_control = c, h.msg_controllen = len;
    if (sendmsg(s, &h, 0) != n) printf("  send %c %d failed\n", what, n);
}
static void get(int s, int peek) {
    char c[256];
    struct iovec v = {buf, 2000};
    struct msghdr h = {.msg_iov = &v, .msg_iovlen = 1, .msg_control = c, .msg_controllen = sizeof c};
    long n = recvmsg(s, &h, MSG_DONTWAIT | (peek ? MSG_PEEK : 0));
    printf("  %s %ld", peek ? "peek" : "recv", n);
    for (struct cmsghdr *m = CMSG_FIRSTHDR(&h); n >= 0 && m; m = CMSG_NXTHDR(&h, m)) {
        if (m->cmsg_type == SCM_RIGHTS) {
            int k = (m->cmsg_len - CMSG_LEN(0)) / sizeof(int);
            printf(" fds %d", k);
            for (int i = 0; i < k; i++) close(((int *)CMSG_DATA(m))[i]);
        } else if (m->cmsg_type == SCM_CREDENTIALS) {
            struct ucred u;
            memcpy(&u, CMSG_DATA(m), sizeof u);
            printf(" from %s", u.pid == getpid() ? "me" : u.pid ? "other" : "nobody");
        }
    }
    printf("\n");
}
static void passcred(int s, int on) { setsockopt(s, SOL_SOCKET, SO_PASSCRED, &on, sizeof on); }
// early: all is sent before accept; reader: SO_PASSCRED on the reading end when it reads (1), or 2: on the listener, so on
// the reading end while all is sent (everything carries its sender), and off when it reads.
static void one(const char *msgs, int early, int reader) {
    static int k;
    struct sockaddr_un a = {.sun_family = AF_UNIX};
    snprintf(a.sun_path + 1, sizeof a.sun_path - 1, "joins-%d", k++);
    socklen_t l = offsetof(struct sockaddr_un, sun_path) + 1 + strlen(a.sun_path + 1);
    int L = socket(AF_UNIX, SOCK_STREAM, 0), c = socket(AF_UNIX, SOCK_STREAM, 0), s = -1;
    passcred(L, reader == 2);
    bind(L, (void *)&a, l), listen(L, 5), connect(c, (void *)&a, l);
    if (!early) s = accept(L, 0, 0);
    printf("%s, sent %s accept, reader asks %d\n", msgs, early ? "before" : "after", reader);
    for (const char *p = msgs; *p; p += 2) put(c, p[0], p[1] == 'L' ? 1000 : 10);
    if (early) s = accept(L, 0, 0);
    passcred(s, reader == 1);
    for (int i = 0; i < 4; i++) get(s, i % 2 == 0);
    close(s), close(c), close(L);
}
int main(void) {
    // Each message: its kind and its length, L 1000 bytes, s 10.
    const char *all[] = {"rLps", "pLrs", "rLrs", "bLps", "cLps", "pLcs", "cLcs", "pLbs", "rLcs", "cLrs", "pLps"};
    for (unsigned i = 0; i < sizeof all / sizeof *all; i++)
        for (int early = 0; early < 2; early++)
            for (int reader = 0; reader < 3; reader++) one(all[i], early, reader);
    return 0;
}
