// Issue #168: chdir through ".." from /proc/self/fd/N of a deleted directory whose parent was
// deleted too, across a store and read-back of the machine. Driven by `issue168_chdir_survives_a_store`
// (abi.rs), which stores the machine while this program waits on its input; the steps and their
// answers are those the same calls take on the host's Linux.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static void say(const char *name, long r) {
    if (r < 0) {
        printf("%s: %s\n", name, strerrorname_np(errno));
    } else {
        printf("%s: ok %ld\n", name, r);
    }
}

int main(void) {
    char c;
    printf("start\n");
    fflush(stdout);
    if (read(0, &c, 1) != 1) { printf("no go\n"); return 1; }
    // Two folders, one in the other; hold the inner one, then delete both.
    const char *parent = "/tmp/issue168_rl";
    const char *child = "/tmp/issue168_rl/child";
    mkdir(parent, 0700);
    mkdir(child, 0700);
    int fd = open(child, O_RDONLY | O_DIRECTORY);
    if (fd < 0) { printf("no fd %d\n", errno); return 1; }
    rmdir(child);
    rmdir(parent);
    printf("held\n");
    fflush(stdout);
    // Wait while the machine is stored and read back.
    if (read(0, &c, 1) != 1) { printf("no go\n"); return 1; }
    char path[64];
    char cwd[256];
    snprintf(path, sizeof path, "/proc/self/fd/%d/..", fd);
    errno = 0;
    long r = chdir(path);
    say("chdir fd/.. after store", r);
    if (r == 0) {
        errno = 0;
        if (getcwd(cwd, sizeof cwd)) {
            printf("getcwd: %s\n", cwd);
        } else {
            printf("getcwd: %s\n", strerrorname_np(errno));
        }
        errno = 0;
        r = chdir("..");
        say("chdir .. after store", r);
        if (r == 0) {
            errno = 0;
            if (getcwd(cwd, sizeof cwd)) {
                printf("getcwd again: %s\n", cwd);
            } else {
                printf("getcwd again: %s\n", strerrorname_np(errno));
            }
        }
        chdir("/");
    }
    close(fd);
    printf("closed\n");
    return 0;
}
