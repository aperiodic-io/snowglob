#include "t.h"
/* A call that sleeps on a number that was given to another file lets the old one go when its process is stopped, and begins again with a
 * fresh look at the number when it is continued. */
static int s[2], n[2], full[2]; static char b[8], body[4096];
static union { char b[CMSG_SPACE(sizeof(int))]; struct cmsghdr h; } c;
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
static void *rd(void *a) { __atomic_store_n(&tid, (int)syscall(SYS_gettid), __ATOMIC_SEQ_CST); long r = recv(s[0], b, 3, 0); printf("recv %ld %.3s\n", r, b); return a; }
/* The parent prints "got the file" only after this thread has printed "sendmsg": both wake when the datagram is read, and
 * without the byte in `said` their lines would come in either order. */
static int said[2];
static void *snd(void *a) {
    struct iovec v = {body, 1};
    struct msghdr m = {.msg_iov = &v, .msg_iovlen = 1, .msg_control = c.b, .msg_controllen = sizeof c.b};
    __atomic_store_n(&tid, (int)syscall(SYS_gettid), __ATOMIC_SEQ_CST);
    long r = sendmsg(full[0], &m, 0);
    printf("sendmsg %ld\n", r);
    write(said[1], "s", 1);
    return a;
}
/* The child says by a byte in `ready` that it has done its part; then it is stopped. */
static int ready[2];
static void stop_and_go(pid_t p, int look) {
    int st; char k; read(ready[0], &k, 1); kill(p, SIGSTOP); waitpid(p, &st, WUNTRACED);
    if (look >= 0) {
        struct pollfd q = {look, POLLIN};
        int x = poll(&q, 1, 1000);
        printf("while stopped: poll %d, hup %d\n", x, x == 1 && (q.revents & POLLHUP) != 0);
    }
    kill(p, SIGCONT); waitpid(p, &st, 0); printf("end %x\n", st);
}
/* 0: the old file is kept by another number. 1: nothing else keeps it, so its peer sees it closed while the process is stopped. */
static void number(int sole) {
    socketpair(AF_UNIX, SOCK_STREAM, 0, s);
    pid_t p = fork();
    if (!p) {
        socketpair(AF_UNIX, SOCK_STREAM, 0, n);
        if (!sole) { int keep = dup(s[0]); (void)keep; } else close(s[1]);
        pthread_t t; pthread_create(&t, 0, rd, 0); asleep();
        dup2(n[0], s[0]); write(ready[1], "r", 1); usleep(250000); write(n[1], "NEW", 3); usleep(50000);
        if (!sole) write(s[1], "OLD", 3);
        pthread_join(t, 0); _exit(0);
    }
    close(s[0]);
    stop_and_go(p, sole ? s[1] : -1);
    close(s[1]);
}
/* sendmsg reads its control message again when it begins again: the file named there now is the one that arrives. */
static void message(void) {
    int old[2], new[2], f;
    socketpair(AF_UNIX, SOCK_DGRAM, 0, full);
    while (send(full[0], body, sizeof body, MSG_DONTWAIT) > 0) {}
    pipe(old); pipe(new); pipe(said); write(old[1], "OLD", 3); write(new[1], "NEW", 3);
    c.h.cmsg_level = SOL_SOCKET; c.h.cmsg_type = SCM_RIGHTS; c.h.cmsg_len = CMSG_LEN(sizeof f);
    pid_t p = fork();
    if (!p) {
        memcpy(CMSG_DATA(&c.h), &old[0], sizeof f);
        pthread_t t; pthread_create(&t, 0, snd, 0); asleep();
        memcpy(CMSG_DATA(&c.h), &new[0], sizeof f); write(ready[1], "r", 1);
        pthread_join(t, 0); _exit(0);
    }
    int st; char k; read(ready[0], &k, 1); kill(p, SIGSTOP); waitpid(p, &st, WUNTRACED); kill(p, SIGCONT); usleep(100000);
    for (int got = 0; !got;) {
        union { char b[CMSG_SPACE(sizeof(int))]; struct cmsghdr h; } g; static char in[4096];
        struct iovec v = {in, sizeof in};
        struct msghdr m = {.msg_iov = &v, .msg_iovlen = 1, .msg_control = g.b, .msg_controllen = sizeof g.b};
        if (recvmsg(full[1], &m, MSG_DONTWAIT) <= 0) { usleep(10000); continue; }
        if (CMSG_FIRSTHDR(&m)) {
            char x[4] = {0}; memcpy(&f, CMSG_DATA(CMSG_FIRSTHDR(&m)), sizeof f);
            read(f, x, 3); close(f);
            read(said[0], &k, 1);
            printf("got the file with %s\n", x); got = 1;
        }
        usleep(1000);
    }
    waitpid(p, &st, 0); printf("end %x\n", st);
}
int main(void) {
    setvbuf(stdout, 0, _IOLBF, 0);
    pipe(ready);
    number(0);
    number(1);
    message();
}
