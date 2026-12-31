// A thread made with CLONE_THREAD|CLONE_VFORK must make its maker wait until the thread ends or execs, as on Linux.
// The child sleeps before it writes a flag the maker reads; if the maker is not blocked, it reads the flag too early.
// A process child made with vfork that execs releases its maker at the exec, not when it ends.
// Compared with Linux; one line each, without numbers that differ between runs (pids, addresses).
#define _GNU_SOURCE
#include <errno.h>
#include <sched.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#ifndef SYS_clone3
#define SYS_clone3 435
#endif

struct clone_args_local {
    uint64_t flags, pidfd, child_tid, parent_tid, exit_signal;
    uint64_t stack, stack_size, tls, set_tid, set_tid_size, cgroup;
};

static volatile int flag = 0;

// The child thread: sleep, then set the flag, then leave. Runs on its own stack.
static int child_fn(void *arg) {
    struct timespec ts = {0, 30000000}; // 30 ms
    nanosleep(&ts, NULL);
    flag = 1;
    return 0;
}

// clone3 making a thread with CLONE_VFORK: the child is started in assembly, which calls child_fn on the new stack.
static long thr3(struct clone_args_local *a, size_t size) {
    long r;
    __asm__ volatile(
        "syscall\n"
        "test %%eax, %%eax\n"
        "jnz 1f\n"
        // Child: switch to the new stack (top = stack + stack_size), call child_fn(NULL), then exit(0).
        "mov 40(%%rdi), %%rsp\n"   // a->stack
        "add 48(%%rdi), %%rsp\n"   // + a->stack_size
        "xor %%edi, %%edi\n"
        "call child_fn\n"
        "xor %%edi, %%edi\n"
        "mov $60, %%eax\n"
        "syscall\n"
        "1:"
        : "=a"(r)
        : "a"((long)SYS_clone3), "D"(a), "S"(size)
        : "rcx", "r11", "memory");
    return r;
}

static const char *er(long r) { return r < 0 ? strerrorname_np(errno) : "ok"; }

int main(int argc, char **argv) {
    // The program again, after an exec from a vfork child: it runs on a while, then ends.
    if (argc > 1) {
        struct timespec ts = {0, 300000000}; // 300 ms
        nanosleep(&ts, NULL);
        return 7;
    }
    setbuf(stdout, 0);
    char *stk = mmap(0, 65536, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (stk == MAP_FAILED) { printf("mmap: %s\n", strerror(errno)); return 1; }

    const uint64_t tf = CLONE_VM | CLONE_FS | CLONE_FILES | CLONE_SIGHAND | CLONE_THREAD | CLONE_SYSVSEM;

    // Old clone through the glibc wrapper, which switches the stack and calls child_fn.
    // If the maker was blocked, the child has finished: flag is 1.
    flag = 0;
    long r = clone(child_fn, stk + 65536, tf | CLONE_VFORK, NULL);
    if (r < 0) {
        printf("clone thread+vfork: %s\n", er(r));
    } else {
        printf("clone thread+vfork: %s, flag at resume %d\n", er(r), flag);
    }

    // clone3 with the same flags.
    flag = 0;
    struct clone_args_local a = {
        .flags = tf | CLONE_VFORK,
        .stack = (uint64_t)stk,
        .stack_size = 65536,
    };
    r = thr3(&a, 88);
    if (r < 0) {
        printf("clone3 thread+vfork: %s\n", er(r));
    } else {
        printf("clone3 thread+vfork: %s, flag at resume %d\n", er(r), flag);
    }

    // A process child made with vfork releases its maker at its exec, while it runs on: its number still names a live
    // thread then, which must not keep the maker waiting until the child ends.
    pid_t p = vfork();
    if (p == 0) {
        execl("/proc/self/exe", "t", "again", (char *)0);
        _exit(127);
    }
    if (p < 0) {
        printf("vfork exec: %s\n", strerrorname_np(errno));
    } else {
        int st = 0;
        pid_t early = waitpid(p, &st, WNOHANG);
        pid_t late = waitpid(p, &st, 0);
        printf("vfork exec: child running at resume %d, then ended %d with %d\n", early == 0, late == p, WEXITSTATUS(st));
    }

    return 0;
}
