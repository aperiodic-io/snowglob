#include "t.h"

struct lock_arg {
    int fd;
    struct flock lock;
    long r;
    int e;
};

static void *lock_wait(void *p) {
    struct lock_arg *a = p;
    errno = 0;
    a->r = fcntl(a->fd, F_OFD_SETLKW, &a->lock);
    a->e = errno;
    return 0;
}

int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    alarm(10);
    char dir[] = "/tmp/fdlockXXXXXX";
    P(mkdtemp(dir) != 0);
    P(chdir(dir));
    int old = open("lock", O_CREAT | O_RDWR, 0600);
    int blocker = open("lock", O_RDWR);
    int replacement = open("other", O_CREAT | O_RDWR, 0600);
    P(old);
    P(blocker);
    P(replacement);
    struct flock wr = {.l_type = F_WRLCK, .l_whence = SEEK_SET};
    struct flock un = {.l_type = F_UNLCK, .l_whence = SEEK_SET};
    P(fcntl(blocker, F_OFD_SETLK, &wr));
    struct lock_arg a = {.fd = old, .lock = wr};
    pthread_t t;
    P(pthread_create(&t, 0, lock_wait, &a));
    usleep(100000);
    int keep = dup(old);
    P(keep);
    P(dup2(replacement, old));
    P(fcntl(blocker, F_OFD_SETLK, &un));
    P(pthread_join(t, 0));
    printf("lock wait = %ld %s\n", a.r, a.r < 0 ? strerrorname_np(a.e) : "");
    int check = open("lock", O_RDWR);
    P(check);
    P(fcntl(check, F_OFD_SETLK, &wr));
    close(check);
    close(keep);
    close(old);
    close(blocker);
    close(replacement);
    unlink("lock");
    unlink("other");
    chdir("/");
    rmdir(dir);
    return 0;
}
