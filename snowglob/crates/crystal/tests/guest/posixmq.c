// POSIX message queues: mq_open, mq_timedsend, mq_timedreceive, mq_getsetattr, mq_unlink.
// A queue survives fork; its memory counts against the machine's limit.
#include "t.h"
#include <mqueue.h>

int main(void) {
    struct mq_attr attr = {.mq_maxmsg = 10, .mq_msgsize = 256};
    mqd_t q = mq_open("/test_queue", O_CREAT | O_RDWR, 0600, &attr);
    P(q >= 0);
    if (q < 0) return 1;

    // Get attributes
    struct mq_attr got;
    P(mq_getattr(q, &got));
    printf("maxmsg=%ld msgsize=%ld curmsgs=%ld\n", got.mq_maxmsg, got.mq_msgsize, got.mq_curmsgs);

    // Send a message
    char buf[256] = "hello world";
    P(mq_send(q, buf, 12, 5));

    // Receive it
    char rbuf[256];
    unsigned prio;
    P(mq_receive(q, rbuf, 256, &prio));
    printf("got: %s prio=%u\n", rbuf, prio);

    // Fork: the queue and its descriptor survive
    pid_t pid = fork();
    if (pid == 0) {
        // Child: send another message
        char cbuf[256] = "from child";
        _exit(mq_send(q, cbuf, 11, 3) == 0 ? 0 : 1);
    }
    int st;
    waitpid(pid, &st, 0);
    printf("child status=%d\n", WEXITSTATUS(st));

    // Parent receives the child's message
    P(mq_receive(q, rbuf, 256, &prio));
    printf("got: %s prio=%u\n", rbuf, prio);

    // Non-blocking receive on empty queue gives EAGAIN
    int flags = fcntl(q, F_GETFL);
    fcntl(q, F_SETFL, flags | O_NONBLOCK);
    P(mq_receive(q, rbuf, 256, &prio));

    // Set non-blocking via mq_setattr
    struct mq_attr newattr = {.mq_flags = O_NONBLOCK};
    struct mq_attr oldattr;
    P(mq_setattr(q, &newattr, &oldattr));
    printf("old flags=%ld\n", oldattr.mq_flags);

    P(mq_close(q));
    P(mq_unlink("/test_queue"));

    // After unlink, open without O_CREAT fails
    P(mq_open("/test_queue", O_RDWR));

    return 0;
}
