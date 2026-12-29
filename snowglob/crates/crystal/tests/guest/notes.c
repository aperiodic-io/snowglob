// Events of inotify: what a read that fails takes with it, and what a full queue tells.
#include "t.h"
#include <sys/inotify.h>
static char dir[64], a[80], b[80];
static void queued(const char *what, int fd) {
    int n = -1;
    ioctl(fd, FIONREAD, &n);
    printf("%s: %d bytes queued\n", what, n);
}
static void touch(const char *p) { close(open(p, O_CREAT | O_RDWR, 0600)); }
static int fresh(void) {
    int fd = inotify_init1(IN_NONBLOCK);
    inotify_add_watch(fd, dir, IN_CREATE | IN_DELETE);
    touch(a), touch(b), unlink(a), unlink(b);
    return fd;
}
int main(void) {
    mkdir("/tmp", 0777);
    sprintf(dir, "/tmp/notes.%d", getpid());
    sprintf(a, "%s/a", dir), sprintf(b, "%s/b", dir);
    P(mkdir(dir, 0700) == 0);
    // 4 events of 32 bytes. A page, and behind it nothing.
    char *m = mmap(0, 8192, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0), *end = m + 4096;
    munmap(end, 4096);
    int fd = fresh();
    queued("before", fd);
    P(read(fd, (void *)1, 4096));
    queued("after a read to nowhere", fd);
    P(read(fd, (void *)1, 40));
    queued("after a second", fd);
    P(read(fd, m, 4096));
    P(read(fd, m, 4096));
    int room[] = {0, 8, 16, 20, 32, 40, 64, 72, 100, 128};
    for (int i = 0; i < 10; i++) {
        close(fd), fd = fresh();
        printf("room for %d\n", room[i]);
        P(read(fd, end - room[i], 4096));
        queued("left", fd);
        P(read(fd, m, 4096));
    }
    // Several places: each is filled by itself.
    int parts[][3] = {{32, 32, 64}, {16, 16, 100}, {40, 100, 0}, {100, 100, 0}, {32, 16, 64}, {0, 100, 0}, {32, 0, 32}, {31, 100, 0}, {0, 0, 0}, {64, 64, 0}};
    for (int i = 0; i < 10; i++) {
        close(fd), fd = fresh();
        struct iovec v[3];
        for (int k = 0; k < 3; k++) v[k] = (struct iovec){m + 200 * k, parts[i][k]};
        memset(m, 0, 600);
        printf("parts %d %d %d\n", parts[i][0], parts[i][1], parts[i][2]);
        P(readv(fd, v, 3));
        queued("left", fd);
        for (int k = 0; k < 3; k++) printf(" %x", ((struct inotify_event *)v[k].iov_base)->mask);
        printf("\n");
        v[1].iov_base = (void *)1;
        P(readv(fd, v, 3));
        queued("left", fd);
    }
    close(fd), fd = fresh();
    P(read(fd, m, 0));
    P(read(fd, m, 4096));
    P(read(fd, m, 0));
    // A full queue takes nothing more, so nobody is told of more.
    close(fd), fd = inotify_init1(IN_NONBLOCK);
    int gone = inotify_add_watch(fd, "/", IN_ATTRIB), w = inotify_add_watch(fd, dir, IN_CREATE | IN_DELETE);
    for (int i = 0; i < 9000; i++) touch(a), unlink(a);
    int ep = epoll_create1(0);
    struct epoll_event ev = {EPOLLIN | EPOLLET};
    P(epoll_ctl(ep, EPOLL_CTL_ADD, fd, &ev));
    P(epoll_wait(ep, &ev, 1, 0));
    P(epoll_wait(ep, &ev, 1, 0));
    P(inotify_rm_watch(fd, gone));
    P(epoll_wait(ep, &ev, 1, 0));
    P(rmdir(dir));
    P(epoll_wait(ep, &ev, 1, 0));
    queued("full", fd);
    P(read(fd, m, 4096));
    P(inotify_add_watch(fd, "/", IN_ATTRIB) == w + 1);
    P(inotify_rm_watch(fd, w + 1));
    P(epoll_wait(ep, &ev, 1, 0));
    return 0;
}
