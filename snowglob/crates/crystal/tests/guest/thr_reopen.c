// A thread with a table of descriptors and a folder of its own reaches its own through /proc/thread-self and task/TID: what it opens
// again and writes to is its file, and what it reads of fdinfo and status is its own too.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <sched.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <unistd.h>
static void cat(const char *who, const char *f) {
    char b[32] = "";
    int d = open(f, O_RDONLY);
    read(d, b, 20);
    close(d);
    printf("%s: %s\n", who, b);
}
static long field(const char *f, const char *w, int base) {
    FILE *g = fopen(f, "r");
    char l[512];
    long v = -1;
    while (g && fgets(l, sizeof l, g))
        if (!strncmp(l, w, strlen(w))) v = strtol(l + strlen(w), 0, base);
    if (g) fclose(g);
    return v;
}
static void link_(const char *as, const char *f) {
    char b[256] = "";
    int n = readlink(f, b, 255);
    printf("%s -> %s\n", as, n < 0 ? strerror(errno) : b);
}
static unsigned long ino(const char *f) {
    struct stat s = {0};
    stat(f, &s);
    return s.st_ino;
}
static void *own(void *x) {
    char f[64], task[64];
    int tid = syscall(SYS_gettid);
    unshare(CLONE_FILES | CLONE_FS);
    int d = open("/thr_reopen/thread", O_RDWR | O_APPEND);
    dup2(d, 100);
    close(d);
    dup2(100, 300);
    umask(077);
    chdir("/thr_reopen/dir");
    sprintf(task, "/proc/self/task/%d", tid);
    // The usual way to open again what an O_PATH descriptor stands for.
    d = open("/proc/thread-self/fd/100", O_WRONLY | O_APPEND);
    printf("open again: %d\n", d < 0 ? errno : 0);
    write(d, "WRITTEN", 7);
    close(d);
    sprintf(f, "%s/fd/100", task);
    link_("task/TID/fd/100", f);
    link_("thread-self/fd/100", "/proc/thread-self/fd/100");
    link_("self/fd/100", "/proc/self/fd/100");
    link_("thread-self/cwd", "/proc/thread-self/cwd");
    sprintf(f, "%s/cwd", task);
    link_("task/TID/cwd", f);
    link_("self/cwd", "/proc/self/cwd");
    printf("through cwd: %d\n", access("/proc/thread-self/cwd/in_dir", F_OK));
    printf("flags of its 100: %lo\n", field("/proc/thread-self/fdinfo/100", "flags:", 8) & 03);
    printf("flags of the leader's 100: %lo\n", field("/proc/self/fdinfo/100", "flags:", 8) & 03);
    printf("its 300: %d, the leader's: %d\n", access("/proc/thread-self/fdinfo/300", F_OK), access("/proc/self/fdinfo/300", F_OK));
    printf("umask %03lo, the leader's %03lo\n", field("/proc/thread-self/status", "Umask:", 8), field("/proc/self/status", "Umask:", 8));
    printf("its table is larger: %d\n",
           field("/proc/thread-self/status", "FDSize:", 10) > field("/proc/self/status", "FDSize:", 10));
    printf("folders of their own: %d %d\n", ino("/proc/thread-self/fd") != ino("/proc/self/fd"),
           ino("/proc/thread-self/fdinfo") != ino("/proc/self/fdinfo"));
    cat("thread's file", "/thr_reopen/thread");
    cat("leader's file", "/thr_reopen/leader");
    return x;
}
static void put(const char *f, const char *text) {
    int d = open(f, O_CREAT | O_TRUNC | O_WRONLY, 0600);
    write(d, text, strlen(text));
    close(d);
}
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    umask(022);
    mkdir("/thr_reopen", 0755);
    mkdir("/thr_reopen/dir", 0755);
    chdir("/thr_reopen");
    put("/thr_reopen/leader", "leader.");
    put("/thr_reopen/thread", "thread.");
    put("/thr_reopen/dir/in_dir", "");
    int d = open("/thr_reopen/leader", O_RDONLY);
    dup2(d, 100);
    close(d);
    pthread_t t;
    pthread_create(&t, 0, own, 0);
    pthread_join(t, 0);
    unlink("/thr_reopen/leader");
    unlink("/thr_reopen/thread");
    unlink("/thr_reopen/dir/in_dir");
    rmdir("/thr_reopen/dir");
    rmdir("/thr_reopen");
    return 0;
}
