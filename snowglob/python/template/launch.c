/* python, python3, pytest: continue in a frozen interpreter; without one, start the real program.
   launch freeze NAME PROGRAM ARGS...: run PROGRAM, whose first fork becomes the frozen process NAME. */
typedef unsigned long u64;
static long sys(long n, long a, long b, long c, long d) {
    register long a7 __asm__("a7") = n, a0 __asm__("a0") = a, a1 __asm__("a1") = b, a2 __asm__("a2") = c, a3 __asm__("a3") = d;
    __asm__ volatile("ecall" : "+r"(a0) : "r"(a7), "r"(a1), "r"(a2), "r"(a3) : "memory");
    return a0;
}
enum { FREEZE = 0x6d6f7401, THAW = 0x6d6f7402, PRCTL = 167, EXEC = 221, EXIT = 93, WRITE = 64 };
#ifndef REAL
#define REAL "/usr/local/bin/"
#endif
static char path[256];
static int eq(const char *a, const char *b) { while (*a && *a == *b) a++, b++; return *a == *b; }
__attribute__((used)) void start(long *sp) {
    long argc = sp[0];
    char **argv = (char **)(sp + 1), **envp = argv + argc + 1;
    char *base = argv[0] ? argv[0] : "";
    for (char *p = base; *p; p++) if (*p == '/') base = p + 1;
    if (eq(base, "launch")) {
        if (argc < 4 || sys(PRCTL, FREEZE, (long)argv[2], 0, 0) < 0) {
            sys(WRITE, 2, (long)"launch: this kernel cannot freeze processes\n", 44, 0);
            sys(EXIT, 125, 0, 0, 0);
        }
        sys(EXEC, (long)argv[3], (long)(argv + 3), (long)envp, 0);
        sys(EXIT, 127, 0, 0, 0);
    }
    sys(PRCTL, THAW, (long)"python", (long)argv, (long)envp);
    char *o = path;
    for (const char *p = REAL; *p;) *o++ = *p++;
    for (const char *p = base; *p && o < path + sizeof path - 1;) *o++ = *p++;
    sys(EXEC, (long)path, (long)argv, (long)envp, 0);
    sys(WRITE, 2, (long)"launch: cannot start the real program\n", 38, 0);
    sys(EXIT, 127, 0, 0, 0);
}
__asm__(".globl _start\n_start: mv a0, sp\n andi sp, sp, -16\n j start\n");
