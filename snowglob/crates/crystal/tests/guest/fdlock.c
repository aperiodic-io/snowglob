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
    a->r = fcntl(a->fd, F_SETLKW, &a->lock);
    a->e = errno;
    return 0;
}

static void child(int old, int replacement, int to_parent, int to_child) {
    struct lock_arg a = {.fd = old, .lock = {.l_type = F_WRLCK, .l_whence = SEEK_SET}};
    pthread_t t;
    assert(pthread_create(&t, 0, lock_wait, &a) == 0);
    usleep(100000);
    int keep = dup(old);
    assert(keep >= 0);
    assert(dup2(replacement, old) == old);
    assert(write(to_parent, "R", 1) == 1);
    assert(pthread_join(t, 0) == 0);
    printf("lock wait = %ld %s\n", a.r, a.r < 0 ? strerrorname_np(a.e) : "");
    assert(write(to_parent, "D", 1) == 1);
    char b;
    assert(read(to_child, &b, 1) == 1);
    close(keep);
    _exit(0);
}

int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    alarm(10);
    char dir[] = "/tmp/fdlockXXXXXX";
    assert(mkdtemp(dir));
    assert(chdir(dir) == 0);
    int old = open("lock", O_CREAT | O_RDWR, 0600);
    int blocker = open("lock", O_RDWR);
    int replacement = open("other", O_CREAT | O_RDWR, 0600);
    assert(old >= 0 && blocker >= 0 && replacement >= 0);
    struct flock wr = {.l_type = F_WRLCK, .l_whence = SEEK_SET};
    struct flock un = {.l_type = F_UNLCK, .l_whence = SEEK_SET};
    assert(fcntl(blocker, F_SETLK, &wr) == 0);
    int to_parent[2], to_child[2];
    assert(pipe(to_parent) == 0 && pipe(to_child) == 0);
    pid_t pid = fork();
    assert(pid >= 0);
    if (pid == 0) {
        close(to_parent[0]);
        close(to_child[1]);
        child(old, replacement, to_parent[1], to_child[0]);
    }
    close(to_parent[1]);
    close(to_child[0]);
    char b;
    assert(read(to_parent[0], &b, 1) == 1);
    assert(fcntl(blocker, F_SETLK, &un) == 0);
    assert(read(to_parent[0], &b, 1) == 1);
    errno = 0;
    long check = fcntl(blocker, F_SETLK, &wr);
    printf("lock check = %ld %s\n", check, check < 0 ? strerrorname_np(errno) : "");
    assert(write(to_child[1], "C", 1) == 1);
    int status;
    assert(waitpid(pid, &status, 0) == pid && status == 0);
    close(old);
    close(blocker);
    close(replacement);
    close(to_parent[0]);
    close(to_child[1]);
    unlink("lock");
    unlink("other");
    chdir("/");
    rmdir(dir);
    return 0;
}
