// What a namespace of one's own gives over another's queue: reopening it through /proc, changing its mode and owner. Run here
// and on Linux.
#include "t.h"
#include <mqueue.h>
#include <grp.h>
#include <sys/prctl.h>
#define KID(...) do { fflush(stdout); pid_t _p = fork(); if (!_p) { alarm(8); __VA_ARGS__; fflush(stdout); _exit(0); } int _s; waitpid(_p, &_s, 0); printf("kid: %s %d\n", WIFSIGNALED(_s) ? "signal" : "exit", WIFSIGNALED(_s) ? WTERMSIG(_s) : WEXITSTATUS(_s)); } while (0)
static void user(int u) { if (setgroups(0, 0) || setresgid(u, u, u) || setresuid(u, u, u)) _exit(9); prctl(PR_SET_DUMPABLE, 1); }

int main(void) {
    struct mq_attr a = {.mq_maxmsg = 4, .mq_msgsize = 64}; char path[64];
    mq_unlink("/x_a"); umask(0);
    puts("== reopen for more, from a namespace of my own");
    mqd_t q = mq_open("/x_a", O_CREAT | O_RDWR | O_NONBLOCK, 0600, &a); mq_send(q, "root's", 7, 0); mq_close(q);
    mqd_t r = mq_open("/x_a", O_RDONLY | O_NONBLOCK), w = mq_open("/x_a", O_WRONLY | O_NONBLOCK);
    KID(user(1000); sprintf(path, "/proc/self/fd/%d", w); P(open(path, O_RDWR) >= 0));
    KID(user(1000); P(unshare(CLONE_NEWUSER | CLONE_NEWIPC)); sprintf(path, "/proc/self/fd/%d", w); int n = open(path, O_RDWR | O_NONBLOCK); P(n >= 0); char b[64] = ""; if (n >= 0) { P(mq_receive(n, b, 64, 0)); puts(b); }
        P(fchmod(r, 0666)); P(fchown(r, 1000, 1000)); P(fchown(r, 0, 0)));
    KID(user(1000); P(unshare(CLONE_NEWUSER)); sprintf(path, "/proc/self/fd/%d", w); P(open(path, O_RDWR) >= 0); P(fchmod(r, 0666)));
    struct stat s1, s2; fstat(r, &s1); fstat(w, &s2); printf("mode %o one inode %d\n", s1.st_mode, s1.st_ino == s2.st_ino);
    KID(user(1000); P(fchmod(r, 0666)); P(fchown(r, 1000, -1)); sprintf(path, "/proc/self/fd/%d", r); P(chmod(path, 0666)); P(chown(path, 1000, 1000)));
    P(fchown(r, 1000, 1000)); KID(user(1000); P(mq_open("/x_a", O_RDWR) >= 0); P(fchmod(r, 0)); P(mq_open("/x_a", O_RDWR) >= 0); P(mq_unlink("/x_a")));
    return 0;
}
