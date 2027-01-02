// Shifts in a seccomp filter program: by a constant, which the load refuses from 32 on, and by the X register, which it can't
// check. Linux runs a classic filter as 32-bit eBPF, whose shift by a register takes the count modulo 32 (`ALU_LSH_X` in
// kernel/bpf/core.c, and the x86 instructions its compiler emits do the same). What the filter computes is read back, byte by
// byte, as the error number of the call it answers.
#define _GNU_SOURCE
#include <errno.h>
#include <linux/filter.h>
#include <linux/seccomp.h>
#include <stddef.h>
#include <stdio.h>
#include <sys/prctl.h>
#include <sys/syscall.h>
#include <unistd.h>
#define ARG(n) (offsetof(struct seccomp_data, args) + 8 * (n))
static long load(struct sock_filter *f, unsigned short n) {
    struct sock_fprog p = {n, f};
    return syscall(SYS_seccomp, SECCOMP_SET_MODE_FILTER, 0, &p) ? -errno : 0;
}
// One byte of the answer to getppid(a, x, byte, how).
static unsigned byte(unsigned a, unsigned x, unsigned b, unsigned how) {
    errno = 0;
    long r = syscall(SYS_getppid, a, x, 8 * b, how);
    return r == -1 ? (unsigned)errno - 256 : 0x1000;
}
static unsigned ask(unsigned a, unsigned x, unsigned how) {
    unsigned v = 0;
    for (unsigned b = 0; b < 4; b++) v |= (byte(a, x, b, how) & 0xff) << (8 * b);
    return v;
}
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    printf("no_new_privs: %d\n", prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0));
    // Constant shifts: 31 is the last the load takes.
    unsigned ks[] = {0, 1, 31, 32, 33, 63, 64, 0xffffffff};
    for (int op = 0; op < 2; op++)
        for (int i = 0; i < 8; i++) {
            struct sock_filter f[] = {
                BPF_STMT(BPF_LD | BPF_IMM, 0x87654321),
                BPF_STMT(BPF_ALU | (op ? BPF_RSH : BPF_LSH) | BPF_K, ks[i]),
                BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ALLOW),
            };
            printf("%s by constant %u: %ld\n", op ? "right" : "left", ks[i], load(f, 3));
        }
    // By X, taken from the call's arguments: A from the first, X from the second, the fourth says which way (0 left,
    // 1 right, 2 left with X given as a constant 33, 3 right with X the length of seccomp_data, 64).
    struct sock_filter f[] = {
        BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(struct seccomp_data, nr)),
        BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_getppid, 1, 0),
        BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ALLOW),
        BPF_STMT(BPF_LD | BPF_W | BPF_ABS, ARG(1)),
        BPF_STMT(BPF_MISC | BPF_TAX, 0),
        BPF_STMT(BPF_LD | BPF_W | BPF_ABS, ARG(3)),
        BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, 0, 5, 0),
        BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, 1, 7, 0),
        BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, 2, 2, 0),
        BPF_STMT(BPF_LDX | BPF_W | BPF_LEN, 0),
        BPF_JUMP(BPF_JMP | BPF_JA, 4, 0, 0),
        BPF_STMT(BPF_LDX | BPF_IMM, 33),
        // left
        BPF_STMT(BPF_LD | BPF_W | BPF_ABS, ARG(0)),
        BPF_STMT(BPF_ALU | BPF_LSH | BPF_X, 0),
        BPF_JUMP(BPF_JMP | BPF_JA, 2, 0, 0),
        // right
        BPF_STMT(BPF_LD | BPF_W | BPF_ABS, ARG(0)),
        BPF_STMT(BPF_ALU | BPF_RSH | BPF_X, 0),
        // the byte asked for, as an error number from 256 on
        BPF_STMT(BPF_ST, 0),
        BPF_STMT(BPF_LD | BPF_W | BPF_ABS, ARG(2)),
        BPF_STMT(BPF_MISC | BPF_TAX, 0),
        BPF_STMT(BPF_LD | BPF_MEM, 0),
        BPF_STMT(BPF_ALU | BPF_RSH | BPF_X, 0),
        BPF_STMT(BPF_ALU | BPF_AND | BPF_K, 0xff),
        BPF_STMT(BPF_ALU | BPF_OR | BPF_K, SECCOMP_RET_ERRNO | 0x100),
        BPF_STMT(BPF_RET | BPF_A, 0),
    };
    printf("filter by X: %ld\n", load(f, sizeof f / sizeof *f));
    unsigned as[] = {1, 0x87654321, 0xffffffff};
    unsigned xs[] = {0, 1, 31, 32, 33, 63, 64, 0xffffffff};
    for (int op = 0; op < 2; op++)
        for (int i = 0; i < 3; i++) {
            printf("%s %#x by X:", op ? "right" : "left", as[i]);
            for (int j = 0; j < 8; j++) printf(" %u=%#x", xs[j], ask(as[i], xs[j], op));
            printf("\n");
        }
    for (int i = 0; i < 3; i++) printf("%#x left by X 33 as a constant: %#x, right by X 64 as the length: %#x\n", as[i],
                                       ask(as[i], 0, 2), ask(as[i], 0, 3));
    // Calls the filter doesn't look at go on.
    printf("getpid: %d\n", getpid() > 0);
    return 0;
}
