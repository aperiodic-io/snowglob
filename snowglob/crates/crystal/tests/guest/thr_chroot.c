// A thread with a root of its own: what maps, the links and mounts say is seen from that root, also in a file opened before.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <sched.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>
static void link_(const char *as, const char *f) {
    char b[256] = "";
    int n = readlink(f, b, 255);
    printf("%s -> %s\n", as, n < 0 ? strerror(errno) : b);
}
static void named(const char *as, int fd) {
    static char all[65536];
    int n = 0, r;
    lseek(fd, 0, SEEK_SET);
    while ((r = read(fd, all + n, sizeof all - 1 - n)) > 0) n += r;
    all[n] = 0;
    char *q = strstr(all, "mapped");
    while (q && q > all && q[-1] != ' ') q--;
    printf("%s: %.*s\n", as, q ? (int)strcspn(q, "\n") : 4, q ? q : "none");
}
static int lines(const char *f) {
    FILE *g = fopen(f, "r");
    char l[1024];
    int n = 0;
    while (g && fgets(l, sizeof l, g)) n++;
    if (g) fclose(g);
    return g ? n : -1;
}
static void *own(void *x) {
    char exe[256] = "", now[256] = "";
    printf("unshare %d\n", unshare(CLONE_FS));
    readlink("/proc/self/exe", exe, 255);
    int maps = open("/proc/self/maps", O_RDONLY), mine = open("/proc/thread-self/maps", O_RDONLY);
    int proc = open("/proc", O_PATH | O_DIRECTORY);
    printf("chroot %d\n", chroot("/thr_chroot/dir") ? errno : 0);
    fchdir(proc);
    named("maps", maps);
    named("its maps", mine);
    link_("thread-self/root", "thread-self/root");
    link_("self/root", "self/root");
    readlink("self/exe", now, 255);
    printf("exe unchanged: %d\n", !strcmp(exe, now));
    printf("mounts it sees: %d, the leader: %d\n", lines("thread-self/mounts") > 0, lines("self/mounts") > 0);
    printf("mountinfo it sees: %d, the leader: %d\n", lines("thread-self/mountinfo") > 0, lines("self/mountinfo") > 0);
    int d = open("/mapped", O_RDONLY);
    dup2(d, 101);
    link_("thread-self/fd/101", "thread-self/fd/101");
    return x;
}
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    mkdir("/thr_chroot", 0755);
    mkdir("/thr_chroot/dir", 0755);
    int d = open("/thr_chroot/dir/mapped", O_CREAT | O_TRUNC | O_RDWR, 0600);
    write(d, "mapped.", 7);
    void *p = mmap(0, 4096, PROT_READ, MAP_PRIVATE, d, 0);
    close(d);
    pthread_t t;
    pthread_create(&t, 0, own, 0);
    pthread_join(t, 0);
    munmap(p, 4096);
    unlink("/thr_chroot/dir/mapped");
    rmdir("/thr_chroot/dir");
    rmdir("/thr_chroot");
    return 0;
}
