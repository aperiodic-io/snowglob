// Mounts on the folder of a process in /proc, and on files in it, as Linux has them: they may be made, and when the process is
// reaped they come off by themselves, as by a lazy unmount, so that a process that gets the number later finds its own folder.
// Also pid 1's folder, and /proc/self, which leads to the caller's. `mounts_on_the_folder_of_a_process_go_with_it` in abi.rs.
#define _GNU_SOURCE
#include <errno.h>
#include <pthread.h>
#include <fcntl.h>
#include <sched.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mount.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>
// Opened before anything covers /proc/self, so that it can still be read.
static int task;
// How often the mount table names `point`.
static int listed(const char *point) {
    int fd = openat(task, "mountinfo", O_RDONLY);
    FILE *f = fd < 0 ? 0 : fdopen(fd, "r");
    char l[1024], p[256];
    int n = 0;
    if (!f) return -1;
    while (fgets(l, sizeof l, f))
        if (sscanf(l, "%*s %*s %*s %*s %255s", p) == 1 && !strcmp(p, point)) n++;
    fclose(f);
    return n;
}
static void say(const char *what, long r) { printf("%s: %s\n", what, r < 0 ? strerrorname_np(errno) : "0"); }
// A child that waits until the pipe is closed.
static pid_t waiting(int *w) {
    int p[2];
    if (pipe(p)) exit(2);
    pid_t c = fork();
    if (!c) {
        char b;
        close(p[1]);
        read(p[0], &b, 1);
        _exit(0);
    }
    close(p[0]);
    *w = p[1];
    return c;
}
static volatile int go_on;
static void *thread(void *w) {
    int tid = gettid();
    write((int)(long)w, &tid, sizeof tid);
    while (!go_on) usleep(1000);
    return 0;
}
static int tp[2], go[2];
// Calls exec once told to; the new program waits to be told again, on the same pipe.
static void *execer(void *x) {
    int tid = gettid();
    char b, fd[16];
    write(tp[1], &tid, sizeof tid);
    read(go[0], &b, 1);
    snprintf(fd, sizeof fd, "%d", go[0]);
    execl("/proc/self/exe", "t", "wait", fd, (char *)0);
    return 0;
}
int main(int argc, char **argv) {
    if (argc == 3 && !strcmp(argv[1], "wait")) {
        char b;
        read(atoi(argv[2]), &b, 1);
        return 0;
    }
    setvbuf(stdout, 0, _IONBF, 0);
    if (unshare(CLONE_NEWNS)) return puts("no mount namespace"), 1;
    if (mount(0, "/", 0, MS_REC | MS_PRIVATE, 0)) return puts("no private mounts"), 1;
    task = open("/proc/thread-self", O_RDONLY | O_DIRECTORY);
    char path[64], file[80];
    int w;

    // A folder of a child.
    pid_t c = waiting(&w);
    snprintf(path, sizeof path, "/proc/%d", c);
    say("tmpfs on the folder of a child", mount("t", path, "tmpfs", 0, 0));
    printf("listed while it lives: %d\n", listed(path));
    snprintf(file, sizeof file, "%s/status", path);
    printf("its status covered: %d\n", access(file, F_OK) != 0);
    snprintf(file, sizeof file, "%s/x", path);
    int f = open(file, O_CREAT | O_WRONLY, 0600);
    printf("a file made there: %d\n", f >= 0);
    close(f);
    close(w);
    waitpid(c, 0, 0);
    printf("listed after it was reaped: %d\n", listed(path));
    say("unmounting it then", umount(path));

    // A file of a child, and the folder of one of its files.
    c = waiting(&w);
    snprintf(path, sizeof path, "/proc/%d/environ", c);
    say("a bind mount on the environ of a child", mount("/dev/null", path, 0, MS_BIND, 0));
    printf("listed while it lives: %d\n", listed(path));
    snprintf(file, sizeof file, "/proc/%d/fd", c);
    say("tmpfs on its fd", mount("t", file, "tmpfs", 0, 0));
    printf("listed while it lives: %d\n", listed(file));
    close(w);
    printf("listed after it ended, not yet reaped: %d %d\n", listed(path), listed(file));
    waitpid(c, 0, 0);
    printf("listed after it was reaped: %d %d\n", listed(path), listed(file));

    // One that ended on top of another: both come off.
    c = waiting(&w);
    snprintf(path, sizeof path, "/proc/%d", c);
    say("tmpfs on the folder again", mount("t", path, "tmpfs", 0, 0));
    say("and one on that", mount("u", path, "tmpfs", 0, 0));
    printf("listed while it lives: %d\n", listed(path));
    close(w);
    waitpid(c, 0, 0);
    printf("listed after it was reaped: %d\n", listed(path));

    // The folder of a thread of a child goes when the thread does, and the child's stays.
    if (pipe(tp) || pipe(go)) return 2;
    c = fork();
    if (!c) {
        pthread_t t;
        pthread_create(&t, 0, thread, (void *)(long)tp[1]);
        char b;
        read(go[0], &b, 1);
        go_on = 1;
        pthread_join(t, 0);
        read(go[0], &b, 1);
        _exit(0);
    }
    int tid;
    if (read(tp[0], &tid, sizeof tid) != sizeof tid) return 2;
    snprintf(path, sizeof path, "/proc/%d/task/%d", c, tid);
    snprintf(file, sizeof file, "/proc/%d/task/%d", c, c);
    say("tmpfs on the folder of a thread of a child", mount("t", path, "tmpfs", 0, 0));
    say("tmpfs on the folder of its first thread", mount("t", file, "tmpfs", 0, 0));
    printf("listed while they live: %d %d\n", listed(path), listed(file));
    write(go[1], "x", 1);
    int n = 0;
    while (listed(path) && n++ < 2000) usleep(1000);
    printf("listed after the thread ended, the first thread's: %d %d\n", listed(path), listed(file));
    write(go[1], "x", 1);
    waitpid(c, 0, 0);
    printf("listed after the child was reaped: %d\n", listed(file));

    // A thread that is not the first calls exec: it takes the first thread's number, and its old folder goes, as when it ends.
    if (pipe(tp) || pipe(go)) return 2;
    c = fork();
    if (!c) {
        pthread_t t;
        pthread_create(&t, 0, execer, 0);
        pause();
        _exit(1);
    }
    if (read(tp[0], &tid, sizeof tid) != sizeof tid) return 2;
    snprintf(path, sizeof path, "/proc/%d/task/%d", c, tid);
    snprintf(file, sizeof file, "/proc/%d/task/%d", c, c);
    say("tmpfs on the folder of a thread that will exec", mount("t", path, "tmpfs", 0, 0));
    say("tmpfs on the folder of the first thread", mount("t", file, "tmpfs", 0, 0));
    write(go[1], "x", 1);
    n = 0;
    while (listed(path) && n++ < 2000) usleep(1000);
    printf("listed after the thread called exec, the first thread's: %d %d\n", listed(path), listed(file));
    write(go[1], "x", 1);
    waitpid(c, 0, 0);
    printf("listed after the child was reaped: %d\n", listed(file));

    // Our own file stays while we live.
    snprintf(path, sizeof path, "/proc/%d/environ", getpid());
    say("a bind mount on our own environ", mount("/dev/null", path, 0, MS_BIND, 0));
    printf("listed: %d\n", listed(path));
    say("unmounting it", umount(path));

    // pid 1.
    say("tmpfs on /proc/1", mount("t", "/proc/1", "tmpfs", 0, 0));
    printf("listed: %d\n", listed("/proc/1"));
    printf("its status covered: %d\n", access("/proc/1/status", F_OK) != 0);
    say("tmpfs on /proc/1/ns under it", mount("t", "/proc/1/ns", "tmpfs", 0, 0));
    say("unmounting /proc/1", umount("/proc/1"));
    printf("its status back: %d\n", access("/proc/1/status", F_OK) == 0);
    say("a bind mount on /proc/1/environ", mount("/dev/null", "/proc/1/environ", 0, MS_BIND, 0));
    printf("listed: %d\n", listed("/proc/1/environ"));
    say("unmounting it", umount("/proc/1/environ"));

    // /proc/self leads to our folder.
    snprintf(path, sizeof path, "/proc/%d", getpid());
    say("tmpfs on /proc/self", mount("t", "/proc/self", "tmpfs", 0, 0));
    printf("listed as /proc/self, as our folder: %d %d\n", listed("/proc/self"), listed(path));
    return 0;
}
