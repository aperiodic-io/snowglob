// atime_bench: times many reads of a small file, for the speed cost of the atime check.
// Not compared with Linux; the host times the run (see the test in abi.rs).
#include "t.h"
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    char d[] = "/tmp/tXXXXXX", b[64];
    assert(mkdtemp(d)); assert(!chdir(d));
    int f = open("a", O_RDWR | O_CREAT | O_EXCL, 0640);
    assert(f >= 0);
    assert(write(f, "hello world", 11) == 11);
    // Many reads of the same byte: the atime check runs on each, the update only on the first.
    for (int i = 0; i < 100000; i++) {
        lseek(f, 0, SEEK_SET);
        if (read(f, b, 1) != 1) return 2;
    }
    printf("done\n");
    P(close(f));
    P(unlink("a"));
    P(chdir("/"));
    P(rmdir(d));
    return 0;
}
