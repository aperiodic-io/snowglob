// A descriptor of a queue outlives the IPC namespace the queue was made in, and never leads to another one's queue.
#include "t.h"
#include <mqueue.h>
int main(void) {
    int sv[2]; socketpair(AF_UNIX, SOCK_STREAM, 0, sv);
    struct mq_attr a = {.mq_maxmsg = 4, .mq_msgsize = 64};
    mqd_t old = -1; char c;
    fflush(stdout);
    pid_t k = fork();
    if (!k) { alarm(5); if (unshare(CLONE_NEWIPC)) _exit(1);
        mqd_t q = mq_open("/inner", O_CREAT | O_RDWR | O_NONBLOCK, 0600, &a); if (q < 0 || mq_send(q, "inner", 6, 1)) _exit(2);
        char cb[CMSG_SPACE(4)] = {0}; struct iovec io = {"x", 1}; struct msghdr m = {.msg_iov = &io, .msg_iovlen = 1, .msg_control = cb, .msg_controllen = sizeof cb};
        struct cmsghdr *h = CMSG_FIRSTHDR(&m); h->cmsg_level = SOL_SOCKET; h->cmsg_type = SCM_RIGHTS; h->cmsg_len = CMSG_LEN(4); memcpy(CMSG_DATA(h), &q, 4);
        _exit(sendmsg(sv[1], &m, 0) == 1 ? 0 : 3); }
    int s; waitpid(k, &s, 0); printf("kid %d\n", WEXITSTATUS(s));
    char cb[CMSG_SPACE(4)]; struct iovec io = {&c, 1}; struct msghdr m = {.msg_iov = &io, .msg_iovlen = 1, .msg_control = cb, .msg_controllen = sizeof cb};
    recvmsg(sv[0], &m, 0); memcpy(&old, CMSG_DATA(CMSG_FIRSTHDR(&m)), 4);
    fflush(stdout);
    k = fork();
    if (!k) { alarm(5); char b[64] = ""; unsigned p;
        // Another namespace, another user's secret: made after the first is gone.
        mqd_t q = mq_open("/secret", O_CREAT | O_RDWR | O_NONBLOCK, 0600, &a); mq_send(q, "secret", 7, 1);
        P(mq_receive(old, b, 64, &p)); printf("through the old descriptor: %s\n", b);
        P(mq_unlink("/secret")); P(mq_close(old)); 
        P(mq_send(q, "still here", 11, 1)); P(mq_receive(q, b, 64, &p)); 
        fflush(stdout); _exit(0); }
    waitpid(k, &s, 0); mq_unlink("/secret");
    return 0;
}
