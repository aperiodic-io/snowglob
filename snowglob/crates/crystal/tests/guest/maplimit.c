// At the limit of mappings (vm.max_map_count): what may still split one, as on Linux; and a copy whose marked area goes
// (MADV_DONTFORK) still comes to be (a part of K6 of the first outside review, found by review 3).
#define _GNU_SOURCE
#include <errno.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <unistd.h>
static const long pg = 4096;
static char *base;
static long n;
static void say(const char *what, int r) { printf("%s: %d %s\n", what, r, r ? strerrorname_np(errno) : ""); }
// Areas of one page with gaps between them, until no more may come; the first has three pages, `big` at the end.
static void fill(long big) {
    for (n = 0; n < 70000; n++) {
        void *p = mmap(base + n * 8 * pg, n == 0 ? big * pg : pg, PROT_READ, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE, -1, 0);
        if (p == MAP_FAILED) break;
    }
}
int main(void) {
    setbuf(stdout, 0);
    char *a = mmap(0, pg, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    say("dontfork", madvise(a, pg, MADV_DONTFORK));
    base = mmap(0, 70000L * 8 * pg, PROT_NONE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE, -1, 0);
    munmap(base, 70000L * 8 * pg);
    fill(5);
    printf("full: %s\n", strerrorname_np(errno));
    say("mprotect in the middle", mprotect(base + pg, pg, PROT_READ | PROT_WRITE));
    say("mprotect at the start", mprotect(base, pg, PROT_READ | PROT_WRITE));
    say("mprotect at the end", mprotect(base + 4 * pg, pg, PROT_READ | PROT_WRITE));
    say("munmap in the middle", munmap(base + 2 * pg, pg));
    say("munmap at the end", munmap(base + 4 * pg, pg));
    say("munmap at the start", munmap(base, pg));
    // One less: one more may come.
    say("munmap of a whole one", munmap(base + 16 * pg, pg));
    say("munmap in the middle", munmap(base + 2 * pg, pg));
    say("mprotect in the middle", mprotect(base + 2 * pg, pg, PROT_READ | PROT_WRITE));
    say("munmap of a whole one", munmap(base + 24 * pg, pg));
    say("mprotect in the middle", mprotect(base + 2 * pg, pg, PROT_READ | PROT_WRITE));
    say("mprotect in the middle", mprotect(base + 1 * pg, pg, PROT_READ | PROT_WRITE));
    say("mprotect in the middle again", mprotect(base + 2 * pg, pg, PROT_NONE));
    pid_t k = fork();
    if (k == 0) _exit(7);
    int st = 0;
    if (k > 0) waitpid(k, &st, 0);
    printf("fork: %d %s, child %x\n", k > 0 ? 0 : -1, k > 0 ? "" : strerrorname_np(errno), st);
    return 0;
}
