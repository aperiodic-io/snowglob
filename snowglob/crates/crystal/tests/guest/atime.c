// atime: a read moves atime under relatime, as Linux does. The mounts say relatime; a read that would
// leave atime behind mtime, or that comes a day after the last one, sets it to now. Compared with this
// host's Linux by `a_read_moves_atime_under_relatime` (abi.rs).
#include "t.h"
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    char d[] = "/tmp/tXXXXXX", b[256];
    assert(mkdtemp(d)); assert(!chdir(d));
    int f = open("a", O_RDWR | O_CREAT | O_EXCL, 0640);
    assert(f >= 0);
    assert(write(f, "hello world", 11) == 11);
    struct stat st;
    time_t now = time(0);
    // Set atime old, mtime now: a read must move atime up (relatime: atime <= mtime).
    struct timespec ts[2] = {{100, 0}, {now, 0}};
    P(futimens(f, ts));
    P(lseek(f, 0, SEEK_SET));
    P(read(f, b, 1));
    P(fstat(f, &st));
    printf("read moves atime past mtime %d\n", st.st_atim.tv_sec >= st.st_mtim.tv_sec);
    // Set atime newer than mtime: a read within a day must not move it (relatime).
    ts[0].tv_sec = now + 100;
    ts[1].tv_sec = now;
    P(futimens(f, ts));
    P(lseek(f, 0, SEEK_SET));
    P(read(f, b, 1));
    P(fstat(f, &st));
    printf("fresh atime kept %d\n", st.st_atim.tv_sec == now + 100);
    P(close(f));
    P(unlink("a"));
    P(chdir("/"));
    P(rmdir(d));
    return 0;
}
