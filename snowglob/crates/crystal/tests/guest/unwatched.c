// An epoll set that somebody else still has forgets the files of a process that closes them all at once: at its end, when it is killed, at exec, with
// close_range, and those that were on their way in a socket. New files, which may get their places, are not reported in their name.
#include "t.h"
#define N 200
enum { EXIT, KILL, EXEC, RANGE, SOCKET, ALL };
static const char *names[] = {"exit", "kill", "exec", "close_range", "socket"};
static int events(int e) {
    struct epoll_event got[2 * N];
    return epoll_wait(e, got, 2 * N, 0);
}
static void one(int how) {
    int e = epoll_create1(0), full[2], done[2], l[N], s[2];
    pipe(full), pipe(done);
    pid_t p = fork();
    if (!p) {
        socketpair(AF_UNIX, SOCK_DGRAM, 0, s);
        for (int i = 0; i < N; i++) {
            l[i] = eventfd(1, how == EXEC ? EFD_CLOEXEC : 0);
            struct epoll_event on = {.events = EPOLLIN, .data.u32 = i};
            if (epoll_ctl(e, EPOLL_CTL_ADD, l[i], &on)) _exit(1);
        }
        if (how == SOCKET) {
            char c[CMSG_SPACE(sizeof l)] = {0};
            struct iovec v = {"x", 1};
            struct msghdr m = {.msg_iov = &v, .msg_iovlen = 1, .msg_control = c, .msg_controllen = sizeof c};
            struct cmsghdr *h = CMSG_FIRSTHDR(&m);
            h->cmsg_level = SOL_SOCKET, h->cmsg_type = SCM_RIGHTS, h->cmsg_len = CMSG_LEN(sizeof l);
            memcpy(CMSG_DATA(h), l, sizeof l);
            if (sendmsg(s[0], &m, 0) != 1) _exit(2);
            for (int i = 0; i < N; i++) close(l[i]);
        }
        char x;
        write(full[1], "", 1), read(done[0], &x, 1);
        if (how == KILL) kill(getpid(), SIGKILL);
        // The new program says that it is there, and stays: what is closed by then was closed by exec.
        dup2(full[1], 0), dup2(done[0], 1);
        if (how == EXEC) execl("/proc/self/exe", "t", "stay", (char *)0);
        if (how == RANGE) syscall(SYS_close_range, l[0], l[N - 1], 0), write(0, "", 1), read(1, &x, 1);
        if (how == SOCKET) close(s[0]), close(s[1]), write(0, "", 1), read(1, &x, 1);
        _exit(0);
    }
    char x;
    int before = (read(full[0], &x, 1), events(e)), st;
    write(done[1], "", 1);
    if (how <= KILL) waitpid(p, &st, 0); else read(full[0], &x, 1);
    int after = events(e);
    for (int i = 0; i < N; i++) l[i] = eventfd(1, 0);
    int fresh = events(e), added = 0;
    for (int i = 0; i < N; i++) {
        struct epoll_event on = {.events = EPOLLIN, .data.u32 = i};
        added += !epoll_ctl(e, EPOLL_CTL_ADD, l[i], &on);
    }
    printf("%s: %d ready, then %d, with new files %d; %d of these added, %d ready\n", names[how], before, after, fresh, added, events(e));
    for (int i = 0; i < N; i++) close(l[i]);
    if (how > KILL) write(done[1], "", 1), waitpid(p, &st, 0);
    printf("%s: ended with %x; %d ready\n", names[how], st, events(e));
    close(e), close(full[0]), close(full[1]), close(done[0]), close(done[1]);
}
int main(int c, char **v) {
    char x;
    if (c > 1) return write(0, "", 1), read(1, &x, 1), 0;
    setvbuf(stdout, 0, _IONBF, 0);
    for (int how = 0; how < ALL; how++) one(how);
    return 0;
}
