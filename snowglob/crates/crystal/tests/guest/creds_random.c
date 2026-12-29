// The same random calls that change who a process is, here and on Linux, and everything a program can read of it after
// each one. Every rule of the transitions is in here, in orders nobody would write by hand.
#define _GNU_SOURCE
#include <errno.h>
#include <grp.h>
#include <linux/capability.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/prctl.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>
// Only these: a host may give its root fewer than all.
static const int HAVE[] = {0 /*CHOWN*/, 1, 3, 4, 5, 6 /*SETGID*/, 7 /*SETUID*/, 8 /*SETPCAP*/, 10, 18, 27, 31};
#define N (int)(sizeof HAVE / sizeof *HAVE)
static unsigned mask;
static unsigned seed;
static unsigned rnd(unsigned n) { seed = seed * 1103515245 + 12345; return (seed >> 16) % n; }
static unsigned id(void) { static const unsigned v[] = {-1, 0, 0, 1, 2, 1000}; return v[rnd(6)]; }
static unsigned caps_of(void) {
    unsigned m = 0;
    for (int i = 0; i < N; i++)
        if (rnd(3)) m |= 1u << HAVE[i];
    return m;
}
static struct __user_cap_header_struct head = {_LINUX_CAPABILITY_VERSION_3, 0};
static unsigned long hash(void) {
    unsigned r[3], g[3], n;
    struct __user_cap_data_struct d[2];
    gid_t groups[8];
    syscall(SYS_getresuid, &r[0], &r[1], &r[2]);
    syscall(SYS_getresgid, &g[0], &g[1], &g[2]);
    syscall(SYS_capget, &head, d);
    unsigned long bound = 0, amb = 0;
    for (int i = 0; i < N; i++) {
        bound |= (unsigned long)(prctl(PR_CAPBSET_READ, HAVE[i], 0, 0, 0) == 1) << i;
        amb |= (unsigned long)(prctl(PR_CAP_AMBIENT, PR_CAP_AMBIENT_IS_SET, HAVE[i], 0, 0) == 1) << i;
    }
    int ng = getgroups(8, groups);
    unsigned long v[] = {r[0], r[1], r[2], g[0], g[1], g[2], syscall(SYS_setfsuid, -1), syscall(SYS_setfsgid, -1),
                         d[0].effective & mask, d[0].permitted & mask, d[0].inheritable & mask, bound, amb,
                         prctl(PR_GET_KEEPCAPS, 0, 0, 0, 0), ng, ng > 0 ? groups[0] : 0, ng > 1 ? groups[1] : 0};
    unsigned long h = 1469598103934665603u;
    for (unsigned i = 0; i < sizeof v / sizeof *v; i++) h = (h ^ (unsigned)v[i]) * 1099511628211u;
    return h;
}
static long step(int *what) {
    errno = 0;
    long r = 0;
    unsigned a = id(), b = id(), c = id();
    switch (*what = rnd(15)) {
    case 0: r = syscall(SYS_setuid, a); break;
    case 1: r = syscall(SYS_setgid, a); break;
    case 2: r = syscall(SYS_setreuid, a, b); break;
    case 3: r = syscall(SYS_setregid, a, b); break;
    case 4: r = syscall(SYS_setresuid, a, b, c); break;
    case 5: r = syscall(SYS_setresgid, a, b, c); break;
    case 6: syscall(SYS_setfsuid, a); break;
    case 7: syscall(SYS_setfsgid, a); break;
    case 8: {
        gid_t g[2] = {rnd(3), 1000};
        r = syscall(SYS_setgroups, rnd(3), g);
        break;
    }
    case 9: {
        unsigned e = caps_of(), p = caps_of(), i = caps_of();
        // Mostly sets that can be granted: within what is there.
        struct __user_cap_data_struct now[2], d[2] = {{0}};
        syscall(SYS_capget, &head, now);
        if (rnd(4)) p &= now[0].permitted, e &= p, i &= now[0].permitted | now[0].inheritable;
        d[0].effective = e, d[0].permitted = p, d[0].inheritable = i;
        r = syscall(SYS_capset, &head, d);
        break;
    }
    case 10: r = prctl(PR_SET_KEEPCAPS, rnd(2), 0, 0, 0); break;
    case 11: r = rnd(3) ? 0 : prctl(PR_CAPBSET_DROP, HAVE[rnd(N)], 0, 0, 0); break;
    case 12: r = prctl(PR_CAP_AMBIENT, PR_CAP_AMBIENT_RAISE, HAVE[rnd(N)], 0, 0); break;
    case 13: r = prctl(PR_CAP_AMBIENT, rnd(4) ? PR_CAP_AMBIENT_LOWER : PR_CAP_AMBIENT_CLEAR_ALL, 0, 0, 0); break;
    case 14: r = rnd(9) ? 0 : prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0); break;
    }
    return r < 0 ? errno : 0;
}
int main(void) {
    for (int i = 0; i < N; i++) mask |= 1u << HAVE[i];
    for (int run = 0; run < 300; run++) {
        fflush(stdout);
        if (!fork()) {
            seed = run * 2654435761u + 7;
            for (int c = 0; c <= 40; c++)
                if (!(mask >> c & 1)) prctl(PR_CAPBSET_DROP, c, 0, 0, 0);
            gid_t g[1] = {0};
            syscall(SYS_setgroups, 1, g);
            struct __user_cap_data_struct d[2] = {{mask, mask, 0}};
            syscall(SYS_capset, &head, d);
            unsigned long all = 0;
            int ok = 0;
            for (int s = 0; s < 60; s++) {
                int what;
                long e = step(&what);
                ok += !e;
                unsigned long h = hash();
                all = all * 31 + h + e;
                // The first few runs step by step, so that a difference says where.
                if (run < 12) printf("run %d step %d call %d errno %ld state %lx\n", run, s, what, e, h & 0xffffff);
            }
            printf("run %d: %d calls went through, %lx\n", run, ok, all);
            fflush(stdout);
            _exit(0);
        }
        wait(0);
    }
    return 0;
}
