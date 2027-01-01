// Who gets SIGIO for a file, asked and set with F_GETOWN_EX and F_SETOWN_EX. glibc answers F_GETOWN itself with
// F_GETOWN_EX, so a kernel without it breaks fcntl(fd, F_GETOWN) of every program built with glibc.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <sys/socket.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>
static int fd;
static const char *kind(int t) { return t == F_OWNER_TID ? "tid" : t == F_OWNER_PID ? "pid" : t == F_OWNER_PGRP ? "pgrp" : "other"; }
// The owner as F_GETOWN_EX gives it, named by whose it is.
static void ex(const char *when) {
    struct f_owner_ex o = {-1, -1};
    long r = syscall(SYS_fcntl, fd, F_GETOWN_EX, &o);
    const char *who = o.pid == 0 ? "nobody" : o.pid == getpid() ? "me" : o.pid == getpgrp() ? "my group" : "another";
    printf("%s: F_GETOWN_EX %ld (%d) %s %s", when, r, r < 0 ? errno : 0, kind(o.type), who);
    // The raw call, and glibc's.
    // The raw call's errno isn't printed: -1 for the group of pid 1, as in the machine, looks like an error to syscall().
    // When the owner is a process group whose id is below 4096, the kernel's answer -id lies in the range that syscall()
    // takes for an error: it returns -1 and sets errno to the id. Read that as the group, as the kernel meant it.
    errno = 0;
    long raw = syscall(SYS_fcntl, fd, F_GETOWN);
    if (raw == -1 && errno == getpgrp()) raw = -getpgrp();
    errno = 0;
    int lib = fcntl(fd, F_GETOWN);
    printf("; F_GETOWN raw %s, glibc %s (%d)\n", raw == getpid() ? "me" : raw == -getpgrp() ? "-my group" : raw == 0 ? "0" : "other",
           lib == getpid() ? "me" : lib == -getpgrp() ? "-my group" : lib == 0 ? "0" : "other", errno);
}
static void set(const char *what, int type, int pid) {
    struct f_owner_ex o = {type, pid};
    long r = syscall(SYS_fcntl, fd, F_SETOWN_EX, &o);
    printf("F_SETOWN_EX %s: %ld (%d)\n", what, r, r < 0 ? errno : 0);
}
int main(void) {
    int sv[2];
    setpgid(0, 0);
    socketpair(AF_UNIX, SOCK_STREAM, 0, sv);
    fd = sv[0];
    ex("new");
    printf("F_SETOWN me: %d\n", fcntl(fd, F_SETOWN, getpid()));
    ex("after F_SETOWN me");
    printf("F_SETOWN -my group: %d\n", fcntl(fd, F_SETOWN, -getpgrp()));
    ex("after F_SETOWN -my group");
    set("pid me", F_OWNER_PID, getpid());
    ex("after pid me");
    set("pgrp my group", F_OWNER_PGRP, getpgrp());
    ex("after pgrp my group");
    set("pid 0", F_OWNER_PID, 0);
    ex("after pid 0");
    set("tid me", F_OWNER_TID, getpid());
    ex("after tid me");
    set("pgrp 0", F_OWNER_PGRP, 0);
    ex("after pgrp 0");
    // Refused: a type that isn't one, an owner that isn't there, a struct that isn't readable.
    set("type 7", 7, getpid());
    set("type -1", -1, getpid());
    set("pid that isn't there", F_OWNER_PID, 999999);
    set("pgrp that isn't there", F_OWNER_PGRP, 999999);
    set("pid -5", F_OWNER_PID, -5);
    errno = 0;
    long r = syscall(SYS_fcntl, fd, F_SETOWN_EX, (void *)8);
    printf("F_SETOWN_EX unreadable: %ld (%d)\n", r, errno);
    errno = 0;
    r = syscall(SYS_fcntl, fd, F_GETOWN_EX, (void *)8);
    printf("F_GETOWN_EX unwritable: %ld (%d)\n", r, errno);
    ex("after the refusals");
    set("pid me", F_OWNER_PID, getpid());
    fflush(stdout);
    // A child sees the file's owner as it was: the owner belongs to the open file, not to the process.
    if (fork() == 0) {
        struct f_owner_ex o = {-1, -1};
        syscall(SYS_fcntl, fd, F_GETOWN_EX, &o);
        printf("in a child: %s %s\n", kind(o.type), o.pid == getppid() ? "the parent" : "another");
        fflush(stdout);
        _exit(0);
    }
    wait(0);
    return 0;
}
