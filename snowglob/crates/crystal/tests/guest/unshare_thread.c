// A thread of a process with several takes cwd, root and umask of its own (CLONE_FS), or a table of descriptors of its own
// (CLONE_FILES), and the others keep theirs. Linux allows that to every thread; it refuses with EINVAL only what a thread can't
// have alone (CLONE_NEWUSER, CLONE_VM, CLONE_SIGHAND, CLONE_THREAD). The tests of snowglob's file system do this (fs/tests/host.rs).
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <sched.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>
static pthread_barrier_t a, b;
static int fd;
static void where(const char *who) {
    char cwd[256] = "?";
    getcwd(cwd, sizeof cwd);
    mode_t m = umask(0);
    umask(m);
    printf("%s: cwd %s, umask %03o, descriptor %s\n", who, cwd, m, fcntl(fd, F_GETFD) < 0 ? "closed" : "open");
}
static void *second(void *x) {
    printf("unshare CLONE_FS: %d\n", unshare(CLONE_FS) ? errno : 0);
    chdir("/tmp");
    umask(077);
    printf("unshare CLONE_FILES: %d\n", unshare(CLONE_FILES) ? errno : 0);
    close(fd);
    printf("unshare CLONE_NEWUSER: %d\n", unshare(CLONE_NEWUSER) ? errno : 0);
    printf("unshare CLONE_VM: %d\n", unshare(CLONE_VM) ? errno : 0);
    printf("unshare CLONE_SIGHAND: %d\n", unshare(CLONE_SIGHAND) ? errno : 0);
    printf("unshare CLONE_THREAD: %d\n", unshare(CLONE_THREAD) ? errno : 0);
    where("the second, after");
    pthread_barrier_wait(&a);
    pthread_barrier_wait(&b);
    return 0;
}
int main(void) {
    mkdir("/tmp", 0777);
    chdir("/");
    umask(022);
    fd = open("/", O_RDONLY);
    pthread_barrier_init(&a, 0, 2);
    pthread_barrier_init(&b, 0, 2);
    pthread_t t;
    pthread_create(&t, 0, second, 0);
    pthread_barrier_wait(&a);
    where("the first, meanwhile");
    pthread_barrier_wait(&b);
    pthread_join(t, 0);
    where("the first, at the end");
    return 0;
}
