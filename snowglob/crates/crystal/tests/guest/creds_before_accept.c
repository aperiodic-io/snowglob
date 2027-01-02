// Who sent a message to an AF_UNIX stream or seqpacket socket that was not accepted yet. Linux's `maybe_add_creds` adds the
// sender's credentials whenever the receiving socket has no `struct socket` yet, as it is before accept: whoever asks for them
// after accept with SO_PASSCRED learns who sent, not the nobody (pid 0, the overflow ids) of a message nobody asked about.
// Messages sent after accept without SO_PASSCRED on either side carry nobody. Found by sockets/seq.py, seed 24367111.
#define _GNU_SOURCE
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>
static void who(const char *what, int s, int peek) {
    char b[8], c[256];
    struct iovec v = {b, sizeof b};
    struct msghdr h = {.msg_iov = &v, .msg_iovlen = 1, .msg_control = c, .msg_controllen = sizeof c};
    long n = recvmsg(s, &h, MSG_DONTWAIT | (peek ? MSG_PEEK : 0));
    printf("%s: %ld", what, n);
    for (struct cmsghdr *m = CMSG_FIRSTHDR(&h); n >= 0 && m; m = CMSG_NXTHDR(&h, m)) {
        if (m->cmsg_level != SOL_SOCKET || m->cmsg_type != SCM_CREDENTIALS) {
            printf(" [%d,%d]", m->cmsg_level, m->cmsg_type);
            continue;
        }
        struct ucred u;
        memcpy(&u, CMSG_DATA(m), sizeof u);
        printf(" pid %s uid %s gid %s", u.pid == getpid() ? "me" : u.pid ? "other" : "0",
               u.uid == getuid() ? "mine" : u.uid == 65534 ? "overflow" : "other",
               u.gid == getgid() ? "mine" : u.gid == 65534 ? "overflow" : "other");
    }
    printf("\n");
}
static void passcred(int s) {
    int one = 1;
    setsockopt(s, SOL_SOCKET, SO_PASSCRED, &one, sizeof one);
}
// listener_asks: SO_PASSCRED on the listener before connect; early: the client sends before accept.
static void one(const char *name, int type, int listener_asks, int early, int client_asks) {
    struct sockaddr_un a = {.sun_family = AF_UNIX};
    snprintf(a.sun_path + 1, sizeof a.sun_path - 1, "creds-%d-%d%d%d", type, listener_asks, early, client_asks);
    socklen_t l = offsetof(struct sockaddr_un, sun_path) + 1 + strlen(a.sun_path + 1);
    int L = socket(AF_UNIX, type, 0), c = socket(AF_UNIX, type, 0);
    if (listener_asks) passcred(L);
    if (client_asks) passcred(c);
    if (bind(L, (void *)&a, l) || listen(L, 5) || connect(c, (void *)&a, l)) {
        printf("%s: setup failed\n", name);
        return;
    }
    if (early) send(c, "a", 1, 0);
    int s = accept(L, 0, 0);
    if (!early) send(c, "b", 1, 0);
    passcred(s);
    char what[128];
    snprintf(what, sizeof what, "%s, listener asks %d, sent %s accept, client asks %d, peek", name, listener_asks, early ? "before" : "after", client_asks);
    who(what, s, 1);
    snprintf(what, sizeof what, "%s, listener asks %d, sent %s accept, client asks %d", name, listener_asks, early ? "before" : "after", client_asks);
    who(what, s, 0);
    close(s);
    close(c);
    close(L);
}
int main(void) {
    const struct { const char *name; int type; } kinds[] = {{"seqpacket", SOCK_SEQPACKET}, {"stream", SOCK_STREAM}};
    for (int k = 0; k < 2; k++)
        for (int i = 0; i < 8; i++) one(kinds[k].name, kinds[k].type, i & 1, !!(i & 2), !!(i & 4));
    // After accept the socket has its `struct socket`: a message sent to a connected pair is nobody's unless one side asked.
    int p[2];
    socketpair(AF_UNIX, SOCK_SEQPACKET, 0, p);
    send(p[0], "c", 1, 0);
    passcred(p[1]);
    who("pair, asked after sending", p[1], 0);
    return 0;
}
