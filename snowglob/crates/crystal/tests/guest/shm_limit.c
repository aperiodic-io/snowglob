// RLIMIT_AS counts what shmat maps like everything else, and RLIMIT_DATA doesn't, as others see that memory too.
#include "t.h"
#define MB (1ul << 20)
static void at(const char *what, int id, void *where, int fl) {
    errno = 0;
    char *p = shmat(id, where, fl);
    printf("%s: %s", what, p == (void *)-1 ? strerrorname_np(errno) : "there");
    if (p != (void *)-1) p[MB] = 1, printf(" %d", shmdt(p));
    printf("\n");
}
static void limit(int what, unsigned long mb) {
    struct rlimit r = {mb * MB, RLIM_INFINITY};
    P(setrlimit(what, &r));
}
int main(void) {
    int big = shmget(IPC_PRIVATE, 128 * MB, IPC_CREAT | 0600), small = shmget(IPC_PRIVATE, 16 * MB, IPC_CREAT | 0600);
    char *hole = (char *)0x200000000000;
    at("without a limit", big, 0, 0);
    limit(RLIMIT_AS, 84);
    at("too big", big, 0, 0);
    at("too big, at a place", big, hole, 0);
    at("too big, only to read", big, 0, SHM_RDONLY | 0);
    at("small", small, 0, 0);
    // In place of something else only what is more counts, and where it doesn't fit, that stays.
    char *m = mmap(hole, 40 * MB, 3, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED, -1, 0);
    P(m == hole);
    m[0] = 7, m[20 * MB] = 9;
    at("in place of too little", big, hole, SHM_REMAP);
    printf("%d %d\n", m[0], m[20 * MB]);
    at("on top of something", small, hole, 0);
    P(mmap(0, 50 * MB, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0) == MAP_FAILED);
    P(shmat(small, hole, SHM_REMAP) == hole);
    printf("%d %d\n", m[0], m[20 * MB]);
    P(shmat(small, hole + 1024 * MB, 0) == (void *)-1 ? 0 : 1);
    int all = 0;
    while (shmat(small, 0, 0) != (void *)-1 && all < 100) all++;
    P(all);
    limit(RLIMIT_AS, 4096);
    limit(RLIMIT_DATA, 1);
    P(shmat(small, 0, 0) != (void *)-1);
    P(mmap(0, 16 * MB, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0) == MAP_FAILED);
    shmctl(big, IPC_RMID, 0), shmctl(small, IPC_RMID, 0);
    return 0;
}
