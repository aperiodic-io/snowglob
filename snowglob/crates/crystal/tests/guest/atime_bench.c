// atime_bench: times many reads or sendfiles of a small file, for the speed cost of the atime check. Modes: read, sendfile
// (into a file), pipe (sendfile into a pipe, which is read empty each time), memfd (read of a memfd, where atime is strict).
// Not compared with Linux; the host times the run (see the test in abi.rs).
#include "t.h"
#include <sys/sendfile.h>
int main(int argc, char **argv) {
    setvbuf(stdout, 0, _IONBF, 0);
    const char *mode = argc > 1 ? argv[1] : "read";
    int send = !strcmp(mode, "sendfile"), pipe_ = !strcmp(mode, "pipe"), memfd = !strcmp(mode, "memfd");
    assert(send || pipe_ || memfd || !strcmp(mode, "read"));
    char d[] = "/tmp/tXXXXXX", b[64];
    assert(mkdtemp(d)); assert(!chdir(d));
    int f = memfd ? memfd_create("a", 0) : open("a", O_RDWR | O_CREAT | O_EXCL, 0640);
    assert(f >= 0);
    assert(write(f, "hello world", 11) == 11);
    int out = -1, pp[2] = {-1, -1};
    if (send) {
        out = open("out", O_RDWR | O_CREAT | O_EXCL, 0640);
        assert(out >= 0);
    }
    if (pipe_) assert(!pipe(pp));
    // Many accesses to the same byte: the atime check runs on each, the update only on the first.
    for (int i = 0; i < 100000; i++) {
        if (send) {
            off_t off = 0;
            assert(lseek(out, 0, SEEK_SET) == 0);
            if (sendfile(out, f, &off, 1) != 1) return 2;
        } else if (pipe_) {
            off_t off = 0;
            if (sendfile(pp[1], f, &off, 1) != 1 || read(pp[0], b, 1) != 1) return 2;
        } else {
            assert(lseek(f, 0, SEEK_SET) == 0);
            if (read(f, b, 1) != 1) return 2;
        }
    }
    printf("done %s\n", mode);
    if (send) { P(close(out)); P(unlink("out")); }
    if (pipe_) { P(close(pp[0])); P(close(pp[1])); }
    P(close(f));
    if (!memfd) P(unlink("a"));
    P(chdir("/"));
    P(rmdir(d));
    return 0;
}
