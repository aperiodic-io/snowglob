/* Random system calls with hostile arguments, from several processes. Must not hurt the host. */
#include "t.h"
static unsigned long s; static char buf[65536];
static unsigned long r(void) { s ^= s << 13; s ^= s >> 7; s ^= s << 17; return s; }
static unsigned long arg(void) {
    switch (r() % 14) {
    case 0: return 0; case 1: return -1; case 2: return 1UL << (r() % 64); case 3: return r();
    case 4: return (unsigned long)buf + r() % sizeof buf; case 5: return (unsigned long)buf + (r() % 8192) * 8; case 6: return (unsigned long)buf + 65536 - r() % 20;
    case 7: return r() % 16; case 8: return r() % 4096; case 9: return 0x7fffffffffffffffUL - r() % 3; case 10: return 0xffffffffUL - r() % 3; case 11: return (1UL << 38) - r() % 5000; case 12: return 4096 * (r() % 64);
    default: return r() % 64; }
}
static void h(int x) {}
int main(int c, char **v) {
    s = atol(v[1]) * 0x9e3779b97f4a7c15UL | 1; int n = atoi(v[2]);
    static const short skip[] = {60, 231, 62, 200, 234, 129, 297, 424, 130, 15, 58}; /* would only end the test early */
    for (int i = 1; i < 32; i++) signal(i, h);
    chdir("/tmp");
    for (int i = 0; i < 65536; i++) buf[i] = r() % 3 ? r() : 0;
    strcpy(buf, "/tmp/f"); strcpy(buf + 8, "/proc/self/fd"); strcpy(buf + 32, "../x"); strcpy(buf + 40, "/dev/ptmx"); strcpy(buf + 56, "/proc");
    for (int i = 0; i < n; i++) {
        unsigned long nr = r() % 336; int k = 0; if (r() % 20 == 0) nr = 400 + r() % 60;
        for (unsigned j = 0; j < sizeof skip / 2; j++) k |= skip[j] == nr; if (k) continue;
        unsigned long a[6]; for (int j = 0; j < 6; j++) a[j] = arg();
        if (nr == 257 && r() % 2) a[0] = -100, a[1] = (unsigned long)buf + (int[]){0, 8, 32, 40, 56}[r() % 5];
        if (nr == 11 || nr == 12 || nr == 10 || nr == 25) if (r() % 4) a[0] = r() % (1UL << 37); /* keep our own memory most of the time */
        if (nr == 56 && r() % 3) { if (!fork()) s ^= i; continue; }
        alarm(1); syscall(nr, a[0], a[1], a[2], a[3], a[4], a[5]);
    }
    return 0;
}
