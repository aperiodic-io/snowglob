#include "t.h"
/* sendmsg sleeps for room with a descriptor in its control message. Linux has read the message and taken the file at the start of the
 * call: what another thread writes there, or closes, afterwards changes nothing about what arrives. */
static int s[2]; static union { char b[CMSG_SPACE(sizeof(int))]; struct cmsghdr h; } c; static long r;
static char body[4096];
static int tid;
/* Wait until the thread that stored its number in `tid` sleeps: no pause is long enough on a slow host. */
static void asleep(void) {
    char p[64], x[512];
    while (!__atomic_load_n(&tid, __ATOMIC_SEQ_CST)) usleep(1000);
    snprintf(p, sizeof p, "/proc/self/task/%d/stat", tid);
    for (int seen = 0; seen < 3;) {
        usleep(2000);
        int f = open(p, O_RDONLY), k = read(f, x, sizeof x - 1);
        close(f);
        char *q = k > 0 ? (x[k] = 0, strrchr(x, ')')) : 0;
        seen = q && q[2] == 'S' ? seen + 1 : 0;
    }
}
static void *snd(void *a) {
    struct iovec v = {body, 1};
    struct msghdr m = {.msg_iov = &v, .msg_iovlen = 1, .msg_control = c.b, .msg_controllen = sizeof c.b};
    __atomic_store_n(&tid, (int)syscall(SYS_gettid), __ATOMIC_SEQ_CST); errno = 0; r = sendmsg(s[0], &m, 0);
    return a;
}
static void one(int type, const char *name) {
    int p[2], q[2];
    socketpair(AF_UNIX, type, 0, s);
    while (send(s[0], body, sizeof body, MSG_DONTWAIT) > 0) {}
    pipe(p); pipe(q); write(p[1], "OLD", 3); write(q[1], "NEW", 3);
    c.h.cmsg_level = SOL_SOCKET; c.h.cmsg_type = SCM_RIGHTS; c.h.cmsg_len = CMSG_LEN(sizeof(int));
    memcpy(CMSG_DATA(&c.h), &p[0], sizeof(int));
    pthread_t t; tid = 0; pthread_create(&t, 0, snd, 0); asleep();
    memcpy(CMSG_DATA(&c.h), &q[0], sizeof(int)); close(p[0]); usleep(100000);
    int files = 0, sent = 0;
    for (;;) {
        static char in[4096]; union { char b[CMSG_SPACE(4 * sizeof(int))]; struct cmsghdr h; } g;
        struct iovec v = {in, sizeof in};
        struct msghdr m = {.msg_iov = &v, .msg_iovlen = 1, .msg_control = g.b, .msg_controllen = sizeof g.b};
        if (recvmsg(s[1], &m, MSG_DONTWAIT) <= 0) {
            /* Once more after the sender has ended: what it sent is there by then. */
            if (sent) break;
            sent = !pthread_tryjoin_np(t, 0); if (!sent) usleep(10000);
            continue;
        }
        if (CMSG_FIRSTHDR(&m)) {
            int f; char x[4] = {0}; memcpy(&f, CMSG_DATA(CMSG_FIRSTHDR(&m)), sizeof f);
            read(f, x, 3); printf("%s: got the file with %s\n", name, x); close(f); files++;
        }
    }
    printf("%s: sendmsg %ld, files %d\n", name, r, files);
    close(s[0]); close(s[1]); close(p[1]); close(q[0]); close(q[1]);
}
int main(void) {
    setvbuf(stdout, 0, _IOLBF, 0);
    one(SOCK_STREAM, "stream");
    one(SOCK_DGRAM, "dgram");
    one(SOCK_SEQPACKET, "seqpacket");
}
