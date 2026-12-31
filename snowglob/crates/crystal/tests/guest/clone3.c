// clone3 and CLONE_PARENT, compared with Linux (gVisor's CloneTest.Clone3* and CloneParent*,
// tests/upstream). One line each, without numbers that differ between runs (pids, addresses).
#define _GNU_SOURCE
#include <errno.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sched.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>

#ifndef SYS_clone3
#define SYS_clone3 435
#endif
#ifndef CLONE_PARENT
#define CLONE_PARENT 0x8000
#endif

struct clone_args_local {
    uint64_t flags, pidfd, child_tid, parent_tid, exit_signal;
    uint64_t stack, stack_size, tls, set_tid, set_tid_size, cgroup;
};

static const char *er(long r) { return r < 0 ? strerrorname_np(errno) : "ok"; }

// A clone3 call on a zeroed 128-byte buffer, so that sizes beyond the struct read zeros.
// If it makes a child, the child leaves at once and the parent reaps it.
// Prints "name: ok" or "name: ERRNO".
static void t3(const char *name, uint64_t flags, uint64_t exit_signal, uint64_t stack, uint64_t stack_size, uint64_t size) {
    static uint64_t buf[16]; // 128 bytes, zeroed
    memset(buf, 0, sizeof buf);
    buf[0] = flags;
    buf[4] = exit_signal;
    buf[5] = stack;
    buf[6] = stack_size;
    errno = 0;
    long r = syscall(SYS_clone3, buf, size);
    if (r == 0) _exit(0);
    if (r > 0) {
        int st;
        waitpid(r, &st, 0);
        printf("%s: ok\n", name);
        return;
    }
    printf("%s: %s\n", name, er(r));
}

// CLONE_PARENT through the old clone: the child's parent is the maker's parent, not the maker.
// The child is not ours to wait for, so it answers through a pipe.
static void parent_old(void) {
    pid_t me = getpid(), par = getppid();
    int p[2];
    if (pipe(p)) { printf("clone CLONE_PARENT: pipe\n"); return; }
    long r = syscall(SYS_clone, CLONE_PARENT | SIGCHLD, 0, 0, 0, 0);
    if (r == 0) {
        char c = (getppid() == par && getppid() != me) ? 'y' : 'n';
        if (write(p[1], &c, 1) != 1) _exit(2);
        _exit(0);
    }
    close(p[1]);
    if (r < 0) {
        printf("clone CLONE_PARENT: %s\n", er(r));
        close(p[0]);
        return;
    }
    char c = 0;
    if (read(p[0], &c, 1) == 1)
        printf("clone CLONE_PARENT: ppid %s\n", c == 'y' ? "ok" : "WRONG");
    else
        printf("clone CLONE_PARENT: no answer\n");
    close(p[0]);
}

// CLONE_PARENT from process 1 of a nested pid namespace. Linux allows it. The init cannot wait
// for the child (it is its brother), so the answer comes through a pipe.
static void parent_from_init(void) {
    int p[2];
    if (pipe(p)) { printf("CLONE_PARENT from init: pipe\n"); return; }
    pid_t p0 = fork();
    if (p0 == 0) {
        close(p[0]);
        // A user namespace first, for the right to make a pid namespace.
        if (unshare(CLONE_NEWUSER | CLONE_NEWPID)) _exit(3);
        pid_t q = fork();
        if (q == 0) {
            // Process 1 of the new namespace. Try CLONE_PARENT through the old clone.
            errno = 0;
            long r = syscall(SYS_clone, CLONE_PARENT | SIGCHLD, 0, 0, 0, 0);
            if (r == 0) _exit(0); // the brother: leave
            char b = r > 0 ? 'y' : (char)errno;
            if (write(p[1], &b, 1) != 1) _exit(2);
            _exit(0);
        }
        close(p[1]);
        int st;
        waitpid(q, &st, 0);
        _exit(WIFEXITED(st) ? WEXITSTATUS(st) : 5);
    }
    close(p[1]);
    int st;
    waitpid(p0, &st, 0);
    char b = 0;
    ssize_t n = read(p[0], &b, 1);
    if (n == 1 && b == 'y')
        printf("CLONE_PARENT from init: ok\n");
    else if (n == 1)
        printf("CLONE_PARENT from init: %s\n", strerrorname_np(b));
    else
        printf("CLONE_PARENT from init: status %x\n", st);
    close(p[0]);
}

int main(void) {
    setbuf(stdout, 0);
    void *stk = mmap(0, 65536, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_STACK, -1, 0);
    if (stk == MAP_FAILED) { printf("no stack\n"); return 1; }

    t3("clone3 plain", 0, SIGCHLD, 0, 0, 88);
    t3("clone3 stack", 0, SIGCHLD, (uint64_t)stk, 65536, 88);
    t3("clone3 size 64", 0, SIGCHLD, 0, 0, 64);
    t3("clone3 size 63", 0, SIGCHLD, 0, 0, 63);
    t3("clone3 size 0", 0, SIGCHLD, 0, 0, 0);
    t3("clone3 exit_signal 65", 0, 65, 0, 0, 88);
    t3("clone3 exit_signal 255", 0, 255, 0, 0, 88);
    t3("clone3 stack no size", 0, SIGCHLD, (uint64_t)stk, 0, 88);
    t3("clone3 size no stack", 0, SIGCHLD, 0, 65536, 88);
    // The low byte of flags is not the signal in clone3; Linux refuses it.
    t3("clone3 flags low byte", SIGCHLD, SIGCHLD, 0, 0, 88);
    // CLONE_PARENT takes the maker's exit signal; a signal of its own is refused.
    t3("clone3 CLONE_PARENT signal", CLONE_PARENT, SIGCHLD, 0, 0, 88);
    t3("clone3 CLONE_PARENT no signal", CLONE_PARENT, 0, 0, 0, 88);

    // set_tid is refused.
    {
        struct clone_args_local a = {0};
        a.exit_signal = SIGCHLD;
        a.set_tid = (uint64_t)&a;
        a.set_tid_size = 1;
        errno = 0;
        long r = syscall(SYS_clone3, &a, 88);
        if (r == 0) _exit(0);
        if (r > 0) { int st; waitpid(r, &st, 0); printf("clone3 set_tid: ok\n"); }
        else printf("clone3 set_tid: %s\n", er(r));
    }

    // Size beyond the newest field: zeros are accepted, garbage is E2BIG, as Linux checks.
    t3("clone3 size 96 zeros", 0, SIGCHLD, 0, 0, 96);
    {
        static uint64_t buf[16];
        memset(buf, 0, sizeof buf);
        buf[4] = SIGCHLD; // exit_signal
        buf[11] = 1;      // bytes 88..95: garbage beyond the newest field
        errno = 0;
        long r = syscall(SYS_clone3, buf, 96);
        if (r == 0) _exit(0);
        if (r > 0) { int st; waitpid(r, &st, 0); printf("clone3 size 96 garbage: ok\n"); }
        else printf("clone3 size 96 garbage: %s\n", er(r));
    }

    parent_old();
    parent_from_init();
    return 0;
}
