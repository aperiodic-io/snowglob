#include "t.h"
int main(void) {
    static char b[70000]; int p[2]; signal(SIGPIPE, SIG_IGN); setvbuf(stdout, 0, _IONBF, 0);
    P(pipe2(p, O_NONBLOCK)); P(read(p[0], b, 1)); long n = 0, r; while ((r = write(p[1], b, 4096)) > 0) n += r; P(n); P(write(p[1], b, 1));
    struct pollfd f[3] = {{p[0], POLLIN}, {p[1], POLLOUT}, {-1, POLLIN}}; P(poll(f, 3, 0)); P(f[0].revents); P(f[1].revents); P(read(p[0], b, 70000));
    P(poll(f, 3, 0)); P(f[1].revents); close(p[0]); P(write(p[1], "x", 1)); P(poll(f + 1, 1, 0)); P(f[1].revents); close(p[1]);
    pipe(p); f[0].fd = p[0]; P(poll(f, 1, 20)); if (!fork()) { usleep(1000); write(p[1], "abc", 3); _exit(0); } close(p[1]); P(read(p[0], b, 10)); P(read(p[0], b, 10)); wait(0); P(poll(f, 1, -1)); P(f[0].revents);
    int q[2]; pipe(q); if (!fork()) { close(q[0]); for (int i = 0; i < 100; i++) { memset(b, i, sizeof b); assert(write(q[1], b, sizeof b) == sizeof b); } _exit(0); } close(q[1]);
    long tot = 0, sum = 0; while ((r = read(q[0], b, 9999)) > 0) { tot += r; for (int i = 0; i < r; i++) sum += b[i]; } P(tot); P(sum); wait(0);
    int e = eventfd(3, EFD_NONBLOCK); uint64_t v; P(read(e, &v, 8)); P(v); P(read(e, &v, 8)); v = 5; P(write(e, &v, 8)); P(write(e, &v, 8)); P(read(e, &v, 8)); P(v); v = -1; P(write(e, &v, 8)); P(read(e, &v, 4));
    e = eventfd(2, EFD_SEMAPHORE); read(e, &v, 8); P(v);
    int s[2]; P(socketpair(AF_UNIX, SOCK_STREAM, 0, s)); int fd = open("/dev/zero", O_RDONLY);
    struct msghdr m = {0}; struct iovec io = {"hi", 2}; char c[CMSG_SPACE(4)] = {0}; m.msg_iov = &io; m.msg_iovlen = 1; m.msg_control = c; m.msg_controllen = sizeof c;
    struct cmsghdr *cm = CMSG_FIRSTHDR(&m); cm->cmsg_level = SOL_SOCKET; cm->cmsg_type = SCM_RIGHTS; cm->cmsg_len = CMSG_LEN(4); memcpy(CMSG_DATA(cm), &fd, 4);
    P(sendmsg(s[0], &m, 0)); close(fd); io.iov_base = b; io.iov_len = 10; memset(c, 0, sizeof c); m.msg_controllen = sizeof c; P(recvmsg(s[1], &m, 0)); memcpy(&fd, CMSG_DATA(CMSG_FIRSTHDR(&m)), 4); b[0] = 1; P(read(fd, b, 10)); P(b[0]);
    P(shutdown(s[0], SHUT_WR)); P(read(s[1], b, 1)); P(write(s[0], "x", 1)); P(write(s[1], "y", 1)); P(read(s[0], b, 5)); close(s[1]); P(read(s[0], b, 5)); P(send(s[0], "z", 1, MSG_NOSIGNAL));
    int d[2]; socketpair(AF_UNIX, SOCK_DGRAM, 0, d); P(send(d[0], "one", 3, 0)); P(send(d[0], "twotwo", 6, 0)); P(recv(d[1], b, 2, 0)); P(recv(d[1], b, 10, MSG_PEEK)); P(recv(d[1], b, 10, 0)); P(recv(d[1], b, 1, MSG_DONTWAIT));
}
