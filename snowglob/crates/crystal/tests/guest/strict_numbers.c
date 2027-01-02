// Strict mode leaves a thread read, write, exit and rt_sigreturn, by amd64's numbers (0, 1, 60, 15) for a call made with
// `syscall`. Linux compares the low 32 bits of the number (`syscall_get_nr` is an int), so high bits don't change the call.
// The same numbers with the x32 bit set, amd64 calls that carry i386's numbers of these four (3, 4, 1, 119), and calls that
// strict mode doesn't leave end the thread with SIGKILL. A call made with `int $0x80` takes i386's numbers, under which
// Linux leaves these four by i386's numbers (kernel/seccomp.c, `__secure_computing_strict` with `get_compat_mode1_syscalls`),
// where it was built with IA32_EMULATION and not started with ia32_emulation=off. Without, the gate of vector 0x80 isn't
// there and the instruction faults before any call is made (arch/x86/kernel/idt.c): SIGSEGV, as for `int $0x81`.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <linux/seccomp.h>
#include <setjmp.h>
#include <signal.h>
#include <stdio.h>
#include <sys/prctl.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>
static long call64(unsigned long nr, long a, long b, long c) {
    long r;
    register long r10 asm("r10") = 0;
    asm volatile("syscall" : "=a"(r) : "a"(nr), "D"(a), "S"(b), "d"(c), "r"(r10) : "rcx", "r11", "memory");
    return r;
}
static long call32(unsigned long nr, long a, long b, long c) {
    long r;
    asm volatile("int $0x80" : "=a"(r) : "a"(nr), "b"(a), "c"(b), "d"(c) : "memory");
    return r;
}
static char buf[8] = "w";
static int out;
// In a child: strict mode, then one call, then a report of its result and an end by amd64's exit.
static void one(const char *what, int by32, unsigned long nr, long a, long b, long c) {
    int p[2];
    pipe(p);
    pid_t pid = fork();
    if (pid == 0) {
        close(p[0]);
        out = p[1];
        if (syscall(SYS_seccomp, SECCOMP_SET_MODE_STRICT, 0, 0)) _exit(100);
        long r = by32 ? call32(nr, a, b, c) : call64(nr, a, b, c);
        char m[3] = {'r', (char)(r < 0 ? 'E' : '0' + (r > 9 ? 9 : r)), (char)(r < 0 ? -r : 0)};
        call64(SYS_write, out, (long)m, 3);
        call64(SYS_exit, 7, 0, 0);
    }
    close(p[1]);
    char m[3] = {0};
    long n = read(p[0], m, 3);
    close(p[0]);
    int st;
    waitpid(pid, &st, 0);
    printf("%s: ", what);
    if (n == 3 && m[1] == 'E') printf("returned -%d, ", m[2]);
    else if (n == 3) printf("returned %c, ", m[1]);
    else printf("no answer, ");
    if (WIFEXITED(st)) printf("exit %d\n", WEXITSTATUS(st));
    else printf("signal %d\n", WTERMSIG(st));
}
static sigjmp_buf back;
static volatile int code;
static volatile long trap, err, at;
static void segv(int s, siginfo_t *i, void *c) {
    greg_t *g = ((ucontext_t *)c)->uc_mcontext.gregs;
    code = i->si_code, trap = g[REG_TRAPNO], err = g[REG_ERR], at = g[REG_RIP];
    siglongjmp(back, 1);
}
// Outside strict mode: what the instruction does, a call or a fault.
static void gate(int vector) {
    extern char int80[], int81[];
    long r = -1;
    if (sigsetjmp(back, 1)) {
        long where = at - (long)(vector == 0x80 ? int80 : int81);
        printf("int $%#x: SIGSEGV, code %d, trap %ld, error %#lx, %ld bytes from the instruction\n", vector, code, trap, err, where);
        return;
    }
    if (vector == 0x80) asm volatile(".globl int80\nint80: int $0x80" : "=a"(r) : "a"(20) : "memory");
    else asm volatile(".globl int81\nint81: int $0x81" : "=a"(r) : "a"(20) : "memory");
    printf("int $%#x: returned %s\n", vector, r == getpid() ? "the pid" : "something else");
}
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    struct sigaction sa = {.sa_sigaction = segv, .sa_flags = SA_SIGINFO | SA_NODEFER};
    sigaction(SIGSEGV, &sa, 0);
    gate(0x81);
    gate(0x80);
    signal(SIGSEGV, SIG_DFL);
    printf("strict with flags: %ld\n", syscall(SYS_seccomp, SECCOMP_SET_MODE_STRICT, 1, 0) ? -errno : 0L);
    printf("strict with an argument: %ld\n", syscall(SYS_seccomp, SECCOMP_SET_MODE_STRICT, 0, buf) ? -errno : 0L);
    int z = open("/dev/null", 0);
    one("write", 0, SYS_write, 1, (long)"", 0);
    one("read of /dev/null", 0, SYS_read, z, (long)buf, 1);
    one("write with high bits in the number", 0, 0x100000000ul | SYS_write, 1, (long)"", 0);
    one("read with high bits in the number", 0, 0xffffffff00000000ul | SYS_read, z, (long)buf, 1);
    one("exit", 0, SYS_exit, 3, 0, 0);
    one("getpid", 0, SYS_getpid, 0, 0, 0);
    one("exit_group", 0, SYS_exit_group, 3, 0, 0);
    one("write by its x32 number", 0, 0x40000000 | SYS_write, 1, (long)"", 0);
    one("read by its x32 number", 0, 0x40000000 | SYS_read, z, (long)buf, 1);
    one("exit by its x32 number", 0, 0x40000000 | SYS_exit, 3, 0, 0);
    one("rt_sigreturn by its x32 number", 0, 0x40000000 | 513, 0, 0, 0);
    one("i386's read number with syscall", 0, 3, z, 0, 0);
    one("i386's write number with syscall", 0, 4, (long)"/", (long)buf, 0);
    one("i386's exit number with syscall, amd64's write", 0, 1, 1, (long)"", 0);
    one("i386's sigreturn number with syscall", 0, 119, -1, -1, -1);
    one("i386's getpid with int 0x80", 1, 20, 0, 0, 0);
    one("amd64's read number with int 0x80", 1, 0, 0, 0, 0);
    one("amd64's exit number with int 0x80", 1, 60, 3, 0, 0);
    one("i386's write with int 0x80", 1, 4, 1, (long)"", 0);
    one("i386's read with int 0x80", 1, 3, z, (long)buf, 1);
    one("i386's exit with int 0x80", 1, 1, 3, 0, 0);
    return 0;
}
