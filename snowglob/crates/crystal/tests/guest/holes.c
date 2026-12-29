// holes: pages of a shared file that are punched out read as zeroes through every mapping of it, in this process and in a child,
// at once and later. Our kernel names the pages of a hole to whoever maps the file, as runs, and the rest of the file stays mapped;
// a mapping that kept a page of a run would show what was there before. As on Linux.
#define _GNU_SOURCE
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <unistd.h>
#define N 48
#define P 4096
static void show(const char *who, volatile char *m) {
    printf("%s:", who);
    for (int i = 0; i < N; i++) printf(" %d", m[i * P]);
    printf("\n");
}
int main(void) {
    setvbuf(stdout, 0, _IOLBF, 0);
    int f = memfd_create("holes", 0), go[2], back[2], st;
    if (f < 0 || ftruncate(f, N * P) || pipe(go) || pipe(back)) return 2;
    char *a = mmap(0, N * P, PROT_READ | PROT_WRITE, MAP_SHARED, f, 0), *b = mmap(0, N * P, PROT_READ, MAP_SHARED, f, 0);
    char *c = mmap(0, N * P, PROT_READ | PROT_WRITE, MAP_PRIVATE, f, 0), x = 0;
    if (a == MAP_FAILED || b == MAP_FAILED || c == MAP_FAILED) return 2;
    for (int i = 0; i < N; i++) a[i * P] = i + 1;
    // Mapped everywhere before the holes: a page of its own in the private mapping, the file's in the others.
    c[12 * P] = 100;
    show("b before", b);
    show("c before", c);
    int pid = fork();
    if (!pid) {
        show("child before", b);
        if (write(back[1], &x, 1) != 1 || read(go[0], &x, 1) != 1) _exit(2);
        show("child after", b);
        show("child's a after", a);
        _exit(0);
    }
    if (read(back[0], &x, 1) != 1) return 2;
    printf("remove 3-4 %d\n", madvise(a + 3 * P, 2 * P, MADV_REMOVE));
    printf("remove 7 %d\n", madvise(a + 7 * P, P, MADV_REMOVE));
    printf("punch 10-39 %d\n", fallocate(f, FALLOC_FL_PUNCH_HOLE | FALLOC_FL_KEEP_SIZE, 10 * P, 30 * P));
    printf("punch 44 %d\n", fallocate(f, FALLOC_FL_PUNCH_HOLE | FALLOC_FL_KEEP_SIZE, 44 * P, P));
    show("b after", b);
    show("c after", c);
    show("a after", a);
    if (write(go[1], &x, 1) != 1 || waitpid(pid, &st, 0) != pid) return 2;
    // Written again, through the alias that was told of the hole.
    a[20 * P] = 9;
    show("b at last", b);
    return WIFEXITED(st) ? WEXITSTATUS(st) : 3;
}
