// A clone of the machine made before a cut keeps its copies when the original cuts: the test clones it while this sleeps
// (`a_clone_keeps_its_copies_when_the_original_cuts`, abi.rs).
#include "t.h"
static sigjmp_buf jb;
static void bus(int s) { siglongjmp(jb, 1); }
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    signal(SIGBUS, bus);
    int f = memfd_create("a", 0);
    assert(!ftruncate(f, 4 * 4096));
    volatile char *p = mmap(0, 4 * 4096, PROT_READ | PROT_WRITE, MAP_PRIVATE, f, 0);
    for (int i = 0; i < 4; i++) p[i * 4096] = 'A' + i;
    printf("ready\n");
    sleep(2);
    printf("before: %c %c %c %c\n", p[0], p[4096], p[2 * 4096], p[3 * 4096]);
    assert(!ftruncate(f, 4096));
    if (!sigsetjmp(jb, 1)) printf("after: %c\n", p[2 * 4096]); else printf("after: bus\n");
    assert(!ftruncate(f, 4 * 4096));
    printf("regrow: %d %d %c\n", p[2 * 4096], p[3 * 4096], p[0]);
    return 0;
}
