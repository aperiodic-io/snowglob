// Ids and capabilities are a thread's. One thread gives up what it has with raw system calls, which change only itself;
// what it and the others may then do, and what /proc says of each, is compared with Linux.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <linux/capability.h>
#include <pthread.h>
#include <sched.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/prctl.h>
#include <sys/resource.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <unistd.h>
static pthread_barrier_t a, b;
static volatile int other;
static void who(const char *name) {
    unsigned r[3], g[3];
    struct __user_cap_header_struct h = {_LINUX_CAPABILITY_VERSION_3, 0};
    struct __user_cap_data_struct d[2];
    syscall(SYS_getresuid, &r[0], &r[1], &r[2]);
    syscall(SYS_getresgid, &g[0], &g[1], &g[2]);
    syscall(SYS_capget, &h, d);
    printf("%s: uid %u %u %u gid %u %u %u fs %ld caps %d groups %d\n", name, r[0], r[1], r[2], g[0], g[1], g[2], syscall(SYS_setfsuid, -1),
           d[0].effective != 0, getgroups(0, 0));
}
static void may(const char *name) {
    int fd = open("/tmp/tc/secret", O_RDONLY);
    printf("%s reads the file: %d\n", name, fd >= 0 ? 0 : errno);
    close(fd);
    fd = open("/tmp/tc/new", O_CREAT | O_WRONLY, 0644);
    struct stat st = {0};
    fstat(fd, &st);
    printf("%s makes a file of: %d %u %u\n", name, fd < 0 ? errno : 0, st.st_uid, st.st_gid);
    close(fd), unlink("/tmp/tc/new");
}
static void status(const char *name, int tid) {
    char path[64], line[256];
    sprintf(path, "/proc/self/task/%d/status", tid);
    FILE *f = fopen(path, "r");
    while (f && fgets(line, sizeof line, f))
        if (!strncmp(line, "Uid:", 4) || !strncmp(line, "Gid:", 4)) printf("%s %s", name, line);
    if (f) fclose(f);
}
static int listener;
static void peer(const char *name) {
    struct sockaddr_un at = {.sun_family = AF_UNIX};
    strcpy(at.sun_path + 1, "threadcreds");
    int c = socket(AF_UNIX, SOCK_STREAM, 0);
    connect(c, (void *)&at, sizeof at);
    int s = accept(listener, 0, 0);
    struct ucred u = {0};
    socklen_t n = sizeof u;
    getsockopt(s, SOL_SOCKET, SO_PEERCRED, &u, &n);
    printf("%s connects as: %u %u, its own process %d\n", name, u.uid, u.gid, u.pid == getpid());
    close(s), close(c);
}
static int tid2;
static void *second(void *arg) {
    tid2 = syscall(SYS_gettid);
    pthread_barrier_wait(&a);
    // Step 1: only the file system user.
    syscall(SYS_setfsuid, 1000);
    who("second, fsuid");
    may("second, fsuid");
    pthread_barrier_wait(&b), pthread_barrier_wait(&a);
    // Step 2: everything, for good.
    gid_t g[2] = {7, 8};
    syscall(SYS_setgroups, 2, g);
    syscall(SYS_setresgid, 1001, 1001, 1001);
    syscall(SYS_setresuid, 1000, 1000, 1000);
    who("second, gone");
    may("second, gone");
    peer("second, gone");
    printf("second signals another process of root: %d\n", kill(other, 0) ? errno : 0);
    printf("second may chroot: %d\n", chroot("/") ? errno : 0);
    // Threads of one process signal each other whoever each of them is by now.
    printf("second signals the first: %d\n", syscall(SYS_tgkill, getpid(), getpid(), 0) ? errno : 0);
    printf("second signals its process: %d\n", kill(getpid(), 0) ? errno : 0);
    printf("second signals its group: %d\n", kill(0, 0) ? errno : 0);
    pthread_barrier_wait(&b), pthread_barrier_wait(&a);
    return 0;
}
static void *waits(void *arg) {
    pthread_barrier_t **b = arg, *up = b[0], *set = b[1];
    pthread_barrier_wait(up);
    pthread_barrier_wait(set);
    return (void *)syscall(SYS_getuid);
}
static void *reader(void *arg) {
    who((char *)arg);
    may((char *)arg);
    return 0;
}
int main(void) {
    mkdir("/tmp/tc", 0777), chmod("/tmp/tc", 0777);
    close(open("/tmp/tc/secret", O_CREAT | O_WRONLY, 0600));
    struct sockaddr_un at = {.sun_family = AF_UNIX};
    strcpy(at.sun_path + 1, "threadcreds");
    listener = socket(AF_UNIX, SOCK_STREAM, 0);
    bind(listener, (void *)&at, sizeof at), listen(listener, 4);
    pthread_barrier_init(&a, 0, 2), pthread_barrier_init(&b, 0, 2);
    pthread_t t, u;
    // Somebody else's process, made while there is one thread.
    if (!(other = fork())) pause(), _exit(0);
    pthread_create(&t, 0, second, 0);
    pthread_barrier_wait(&a);
    pthread_barrier_wait(&b);
    who("first after fsuid");
    may("first after fsuid");
    status("status of the second", tid2);
    status("status of the first", getpid());
    pthread_barrier_wait(&a);
    pthread_barrier_wait(&b);
    who("first after all");
    may("first after all");
    peer("first after all");
    status("status of the second", tid2);
    status("status of the first", getpid());
    // A thread made now has what its maker has.
    pthread_create(&u, 0, reader, "third, made by the first"), pthread_join(u, 0);
    pthread_barrier_wait(&a);
    pthread_join(t, 0);
    // What the C library does for setuid reaches every thread.
    pthread_barrier_init(&a, 0, 2);
    fflush(stdout);
    if (!fork()) {
        pthread_t v;
        setgid(1001), setuid(1000);
        who("child, after setuid");
        pthread_create(&v, 0, reader, "child's thread"), pthread_join(v, 0);
        _exit(0);
    }
    wait(0);
    if (!fork()) {
        // Fifty threads that are anywhere: the C library stops each and makes it call for itself.
        static pthread_barrier_t up, set;
        pthread_t v[50];
        pthread_barrier_init(&up, 0, 51), pthread_barrier_init(&set, 0, 51);
        for (int i = 0; i < 50; i++) pthread_create(&v[i], 0, waits, (void *[]){&up, &set});
        pthread_barrier_wait(&up);
        int r = setuid(1000);
        pthread_barrier_wait(&set);
        long changed = 0;
        for (int i = 0; i < 50; i++) {
            void *got;
            pthread_join(v[i], &got);
            changed += (long)got == 1000;
        }
        printf("setuid: %d, threads that changed: %ld, the caller: %ld\n", r, changed, syscall(SYS_getuid));
        _exit(0);
    }
    wait(0);
    kill(other, SIGKILL), wait(0);
    unlink("/tmp/tc/secret"), rmdir("/tmp/tc");
    return 0;
}
