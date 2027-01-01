// Reproductions for the four differences from Linux of issue #168, reduced to the calls themselves.
// Compared with this host's Linux by `issue168_differences` (abi.rs).
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/types.h>
#include <unistd.h>

static void say(const char *name, long r) {
    if (r < 0) {
        printf("%s: %s\n", name, strerrorname_np(errno));
    } else {
        printf("%s: ok %ld\n", name, r);
    }
}

// 1. Epoll nesting: A holds B, B holds C, C holds D. Linux allows this (limit 4); a cycle is ELOOP.
static void epoll_nesting(void) {
    int a = epoll_create1(0);
    int b = epoll_create1(0);
    int c = epoll_create1(0);
    int d = epoll_create1(0);
    struct epoll_event ev = {.events = EPOLLIN, .data.u64 = 0};
    errno = 0;
    long r = epoll_ctl(a, EPOLL_CTL_ADD, b, &ev);
    say("epoll A<-B", r);
    errno = 0;
    r = epoll_ctl(b, EPOLL_CTL_ADD, c, &ev);
    say("epoll B<-C", r);
    errno = 0;
    r = epoll_ctl(c, EPOLL_CTL_ADD, d, &ev);
    say("epoll C<-D", r);
    // A cycle: adding A to D would close the loop A<-B<-C<-D<-A.
    errno = 0;
    r = epoll_ctl(d, EPOLL_CTL_ADD, a, &ev);
    say("epoll D<-A cycle", r);
    // Self: adding an epoll to itself.
    errno = 0;
    r = epoll_ctl(a, EPOLL_CTL_ADD, a, &ev);
    say("epoll A<-A self", r);
    close(a); close(b); close(c); close(d);
}

// 2. chdir into /proc/self/fd/N of a deleted directory, and of one whose parent was deleted too.
static void chdir_deleted(void) {
    const char *dir = "/tmp/issue168_dir";
    mkdir(dir, 0700);
    int fd = open(dir, O_RDONLY | O_DIRECTORY);
    if (fd < 0) { printf("chdir_deleted: no fd %d\n", errno); return; }
    rmdir(dir);
    char path[64];
    snprintf(path, sizeof path, "/proc/self/fd/%d", fd);
    errno = 0;
    long r = chdir(path);
    say("chdir /proc/self/fd of deleted dir", r);
    if (r == 0) {
        char cwd[256];
        errno = 0;
        if (getcwd(cwd, sizeof cwd)) {
            printf("chdir_deleted getcwd: %s\n", cwd);
        } else {
            printf("chdir_deleted getcwd: %s\n", strerrorname_np(errno));
        }
        chdir("/");
    }
    close(fd);
    // Now with the parent deleted too: a/b, open b, delete b, delete a, chdir to fd of b.
    const char *parent = "/tmp/issue168_parent";
    const char *child = "/tmp/issue168_parent/child";
    mkdir(parent, 0700);
    mkdir(child, 0700);
    fd = open(child, O_RDONLY | O_DIRECTORY);
    if (fd < 0) { printf("chdir_deleted2: no fd %d\n", errno); return; }
    rmdir(child);
    rmdir(parent);
    snprintf(path, sizeof path, "/proc/self/fd/%d", fd);
    errno = 0;
    r = chdir(path);
    say("chdir /proc/self/fd of deleted dir, parent deleted too", r);
    if (r == 0) {
        char cwd[256];
        errno = 0;
        if (getcwd(cwd, sizeof cwd)) {
            printf("chdir_deleted2 getcwd: %s\n", cwd);
        } else {
            printf("chdir_deleted2 getcwd: %s\n", strerrorname_np(errno));
        }
        chdir("/");
    }
    close(fd);
}

// 2b. chdir through ".." from /proc/self/fd/N of a deleted directory whose parent was deleted too.
// Linux goes there: the way up stays open while a descriptor holds the directory.
static void chdir_deleted_dotdot(void) {
    const char *parent = "/tmp/issue168_pp";
    const char *child = "/tmp/issue168_pp/child";
    mkdir(parent, 0700);
    mkdir(child, 0700);
    int fd = open(child, O_RDONLY | O_DIRECTORY);
    if (fd < 0) { printf("chdir_dotdot: no fd %d\n", errno); return; }
    rmdir(child);
    rmdir(parent);
    char path[64];
    char cwd[256];
    snprintf(path, sizeof path, "/proc/self/fd/%d/..", fd);
    errno = 0;
    long r = chdir(path);
    say("chdir fd/.. parent deleted", r);
    if (r == 0) {
        errno = 0;
        if (getcwd(cwd, sizeof cwd)) {
            printf("chdir fd/.. getcwd: %s\n", cwd);
        } else {
            printf("chdir fd/.. getcwd: %s\n", strerrorname_np(errno));
        }
        // One more ".." reaches /tmp, where files can be made.
        errno = 0;
        r = chdir("..");
        say("chdir .. again", r);
        if (r == 0) {
            errno = 0;
            if (getcwd(cwd, sizeof cwd)) {
                printf("chdir .. again getcwd: %s\n", cwd);
            } else {
                printf("chdir .. again getcwd: %s\n", strerrorname_np(errno));
            }
            int t = open("issue168_probe", O_CREAT | O_WRONLY, 0600);
            if (t < 0) {
                printf("create in landed dir: %s\n", strerrorname_np(errno));
            } else {
                printf("create in landed dir: ok\n");
                close(t);
                unlink("issue168_probe");
            }
        }
        chdir("/");
    }
    // The whole way at once.
    snprintf(path, sizeof path, "/proc/self/fd/%d/../..", fd);
    errno = 0;
    r = chdir(path);
    say("chdir fd/../.. parent deleted", r);
    if (r == 0) {
        errno = 0;
        if (getcwd(cwd, sizeof cwd)) {
            printf("chdir fd/../.. getcwd: %s\n", cwd);
        } else {
            printf("chdir fd/../.. getcwd: %s\n", strerrorname_np(errno));
        }
        chdir("/");
    }
    close(fd);
}

// 3. getdents into a buffer shorter than the count says: the count spans a page that is not mapped.
static void getdents_short(void) {
    const char *dir = "/tmp/issue168_dents";
    mkdir(dir, 0700);
    // Enough entries to exceed one page of getdents64 output.
    for (int i = 0; i < 200; i++) {
        char p[128];
        snprintf(p, sizeof p, "%s/file_%03d_with_a_long_name", dir, i);
        int f = open(p, O_CREAT | O_WRONLY, 0600);
        if (f >= 0) close(f);
    }
    int d = open(dir, O_RDONLY | O_DIRECTORY);
    if (d < 0) { printf("getdents_short: no dir %d\n", errno); return; }
    // Three pages; only the first is accessible. The count spans all three, the buffer only the first.
    char *buf = mmap(NULL, 3 * 4096, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (buf == MAP_FAILED) { printf("getdents_short: no mmap %d\n", errno); close(d); return; }
    mprotect(buf + 4096, 2 * 4096, PROT_NONE);
    errno = 0;
    long r = syscall(SYS_getdents64, d, buf, 3 * 4096);
    // The exact count depends on the filesystem; what matters is that entries that fit are returned,
    // not EFAULT. Print whether some entries came back and whether fewer than asked.
    if (r < 0) {
        printf("getdents short buffer: %s\n", strerrorname_np(errno));
    } else {
        printf("getdents short buffer: entries %d partial %d\n", r > 0, r < 3 * 4096);
    }
    // A second call continues from where the first stopped.
    errno = 0;
    r = syscall(SYS_getdents64, d, buf, 3 * 4096);
    if (r < 0) {
        printf("getdents short buffer again: %s\n", strerrorname_np(errno));
    } else {
        printf("getdents short buffer again: entries %d partial %d\n", r > 0, r < 3 * 4096);
    }
    munmap(buf, 3 * 4096);
    close(d);
    char p[128];
    for (int i = 0; i < 200; i++) {
        snprintf(p, sizeof p, "%s/file_%03d_with_a_long_name", dir, i);
        unlink(p);
    }
    rmdir(dir);
}

int main(void) {
    epoll_nesting();
    chdir_deleted();
    chdir_deleted_dotdot();
    getdents_short();
    return 0;
}
