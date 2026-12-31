// atime_bench: times many reads or sendfiles of a small file, for the speed cost of the atime check.
// Not compared with Linux; the host times the run (see the test in abi.rs).
#include "t.h"
#include <sys/sendfile.h>
int main(int argc, char **argv) {
    setvbuf(stdout, 0, _IONBF, 0);
    int send = argc > 1 && !strcmp(argv[1], "sendfile");
    assert(argc == 1 || send || !strcmp(argv[1], "read"));
    char d[] = "/tmp/tXXXXXX", b[64];
    assert(mkdtemp(d)); assert(!chdir(d));
    int f = open("a", O_RDWR | O_CREAT | O_EXCL, 0640);
    assert(f >= 0);
    assert(write(f, "hello world", 11) == 11);
    int out = -1;
    if (send) {
        out = open("out", O_RDWR | O_CREAT | O_EXCL, 0640);
        assert(out >= 0);
    }
    // Many accesses to the same byte: the atime check runs on each, the update only on the first.
    for (int i = 0; i < 100000; i++) {
        if (send) {
            off_t off = 0;
            assert(lseek(out, 0, SEEK_SET) == 0);
            if (sendfile(out, f, &off, 1) != 1) return 2;
        } else {
            assert(lseek(f, 0, SEEK_SET) == 0);
            if (read(f, b, 1) != 1) return 2;
        }
    }
    printf("done %s\n", send ? "sendfile" : "read");
    if (send) { P(close(out)); P(unlink("out")); }
    P(close(f));
    P(unlink("a"));
    P(chdir("/"));
    P(rmdir(d));
    return 0;
}
