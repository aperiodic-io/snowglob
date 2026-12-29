// Near the limit of mappings `mremap` refuses to move as Linux does, before anything moved; it never loses what it was to move
// (found in the review of the repair of the limit: the old place was unmapped only after the pages had gone, and that was refused).
// One child for each number of mappings given back before the call.
#define _GNU_SOURCE
#include <errno.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <unistd.h>
static int maps(void) {
    FILE *f = fopen("/proc/self/maps", "r");
    int n = 0, c;
    if (!f) return -1;
    while ((c = fgetc(f)) != EOF) n += c == '\n';
    fclose(f);
    return n;
}
static void one(int k) {
    long pg = 4096;
    char *base = mmap(0, 70000L * 4 * pg, PROT_NONE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE, -1, 0);
    munmap(base, 70000L * 4 * pg);
    char *three = mmap(base, 3 * pg, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE, -1, 0);
    three[pg] = 'm';
    long n = 1;
    for (; n < 70000; n++)
        if (mmap(base + n * 4 * pg, pg, PROT_READ, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE, -1, 0) == MAP_FAILED) break;
    for (int i = 1; i <= k; i++) munmap(base + (n - i) * 4 * pg, pg);
    int before = maps();
    void *r = mremap(three + pg, pg, 2 * pg, MREMAP_MAYMOVE);
    int e = errno;
    printf("%d given back, mremap of the middle: %s %s", k, r == MAP_FAILED ? "-1" : "moved", r == MAP_FAILED ? strerrorname_np(e) : "");
    if (r == MAP_FAILED) printf(", the middle still has its byte: %d", three[pg] == 'm');
    else printf(", the byte came along: %d", ((char *)r)[0] == 'm');
    printf(", mappings %+d\n", maps() - before);
}
int main(void) {
    setbuf(stdout, 0);
    for (int k = 0; k <= 6; k++) {
        pid_t p = fork();
        if (p == 0) {
            one(k);
            _exit(0);
        }
        int st;
        waitpid(p, &st, 0);
    }
    return 0;
}
