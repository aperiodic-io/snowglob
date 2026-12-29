// holes: pages of a shared file that are punched out read as zeroes through every mapping of it, in this process, in a thread of it and
// in a child, at once. Our kernel names the pages of a hole to whoever maps the file, as runs, and the rest of the file stays mapped; a
// mapping that kept a page of a run would show what was there before. With more runs than it names, any page of the file. As on Linux.
#define _GNU_SOURCE
#include <fcntl.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <unistd.h>
#define N 200
#define P 4096
static char *a, *b, *c;
static int tgo[2], tback[2];
static void show(const char *who, volatile char *m) {
    printf("%s:", who);
    for (int i = 0; i < N; i++) printf(" %d", m[i * P]);
    printf("\n");
}
// Has read every page before, and reads again after each step of the holes.
static void *reader(void *_) {
    char x;
    show("thread before", b);
    for (int k = 0; k < 2; k++) {
        if (write(tback[1], &x, 1) != 1 || read(tgo[0], &x, 1) != 1) exit(2);
        show(k ? "thread at last" : "thread after", b);
    }
    return 0;
}
static void step(void) {
    char x = 0;
    if (write(tgo[1], &x, 1) != 1 || read(tback[0], &x, 1) != 1) exit(2);
}
int main(void) {
    setvbuf(stdout, 0, _IOLBF, 0);
    int f = memfd_create("holes", 0), go[2], back[2], st;
    if (f < 0 || ftruncate(f, N * P) || pipe(go) || pipe(back) || pipe(tgo) || pipe(tback)) return 2;
    a = mmap(0, N * P, PROT_READ | PROT_WRITE, MAP_SHARED, f, 0), b = mmap(0, N * P, PROT_READ, MAP_SHARED, f, 0);
    c = mmap(0, N * P, PROT_READ | PROT_WRITE, MAP_PRIVATE, f, 0);
    char x = 0;
    if (a == MAP_FAILED || b == MAP_FAILED || c == MAP_FAILED) return 2;
    for (int i = 0; i < N; i++) a[i * P] = i % 100 + 1;
    // Mapped everywhere before the holes: a page of its own in the private mapping, the file's in the others.
    c[12 * P] = 101;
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
    pthread_t t;
    if (read(back[0], &x, 1) != 1 || pthread_create(&t, 0, reader, 0)) return 2;
    if (read(tback[0], &x, 1) != 1) return 2;
    printf("remove 3-4 %d\n", madvise(a + 3 * P, 2 * P, MADV_REMOVE));
    printf("remove 7 %d\n", madvise(a + 7 * P, P, MADV_REMOVE));
    printf("punch 10-39 %d\n", fallocate(f, FALLOC_FL_PUNCH_HOLE | FALLOC_FL_KEEP_SIZE, 10 * P, 30 * P));
    printf("punch 44 %d\n", fallocate(f, FALLOC_FL_PUNCH_HOLE | FALLOC_FL_KEEP_SIZE, 44 * P, P));
    show("b after", b);
    show("c after", c);
    show("a after", a);
    step();
    if (write(go[1], &x, 1) != 1 || waitpid(pid, &st, 0) != pid) return 2;
    // Every other page, then one hole over 71 runs: more than are named one by one.
    for (int i = 61; i < N; i += 2) madvise(a + i * P, P, MADV_REMOVE);
    printf("remove 50-199 %d\n", madvise(a + 50 * P, (N - 50) * P, MADV_REMOVE));
    show("b past the bound", b);
    show("c past the bound", c);
    // Written again, through the alias that was told of the hole.
    a[20 * P] = 9;
    show("b at last", b);
    if (write(tgo[1], &x, 1) != 1 || pthread_join(t, 0)) return 2;
    return WIFEXITED(st) ? WEXITSTATUS(st) : 3;
}
