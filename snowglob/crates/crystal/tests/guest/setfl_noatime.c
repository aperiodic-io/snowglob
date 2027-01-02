// fcntl(F_SETFL, O_NOATIME) is for the owner of a file, or who may act as the owner, as open's O_NOATIME is: anybody else
// could read a file of somebody else and leave no trace in its atime. Started as root; run here and on Linux.
#include "t.h"
#define NOATIME 01000000
static void set(const char *what, int fd) {
    // What the refused call asks for beside O_NOATIME isn't set either, nor is O_ASYNC, which has a way of its own.
    int had = fcntl(fd, F_GETFL);
    errno = 0;
    int r = fcntl(fd, F_SETFL, had | NOATIME | O_NONBLOCK | O_ASYNC), e = errno, now = fcntl(fd, F_GETFL);
    printf("%s: %d %s, noatime %d nonblock %d async %d\n", what, r, r ? strerrorname_np(e) : "ok", !!(now & NOATIME),
           !!(now & O_NONBLOCK), !!(now & O_ASYNC));
    errno = 0;
    r = fcntl(fd, F_SETFL, O_NONBLOCK);
    printf("  without it: %d\n", r);
    fcntl(fd, F_SETFL, had);
}
static int file(int uid) {
    int fd = memfd_create("f", 0);
    fchmod(fd, 0644);
    fchown(fd, uid, uid);
    char name[64];
    sprintf(name, "/proc/self/fd/%d", fd);
    int r = open(name, O_RDONLY);
    close(fd);
    return r;
}
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    int roots = file(0), own = file(1000), marked = file(0), p[2], s[2], q[2];
    pipe(p), socketpair(AF_UNIX, SOCK_STREAM, 0, s);
    int ev = eventfd(0, 0), null = open("/dev/null", O_RDONLY), proc = open("/proc/version", O_RDONLY);
    set("root, root's file", roots);
    set("root, a user's file", own);
    P(fcntl(marked, F_SETFL, NOATIME));
    P(setresgid(1000, 1000, 1000));
    P(setresuid(1000, 1000, 1000));
    set("user, root's file", roots);
    set("user, own file", own);
    set("user, root's pipe", p[0]);
    set("user, root's socket", s[0]);
    set("user, an eventfd", ev);
    set("user, /dev/null", null);
    set("user, /proc/version", proc);
    pipe(q);
    set("user, own pipe", q[0]);
    // A mark that is there may stay, and be taken away, but not come back.
    P(fcntl(marked, F_SETFL, NOATIME | O_NONBLOCK));
    P(fcntl(marked, F_SETFL, 0));
    P(fcntl(marked, F_SETFL, NOATIME));
    return 0;
}
