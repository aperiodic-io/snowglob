// fallocate_blocks: fallocate reserves blocks, so st_blocks counts them before anything is written,
// as Linux does on tmpfs. A program that asks whether a file fits (a database, an installer) must not
// be told "no room" when the space was reserved. Compared with this host's Linux by
// `fallocate_reserves_blocks` (abi.rs).
#include "t.h"
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    char d[] = "/tmp/tXXXXXX";
    assert(mkdtemp(d)); assert(!chdir(d));
    struct stat st;
    // A plain file: fallocate without KEEP_SIZE grows it and reserves blocks.
    int f = open("a", O_RDWR | O_CREAT | O_EXCL, 0640);
    assert(f >= 0);
    P(fallocate(f, 0, 0, 8192));
    P(fstat(f, &st));
    printf("fallocate size %ld blocks %ld\n", (long)st.st_size, (long)st.st_blocks);
    printf("blocks reserved %d\n", st.st_blocks >= 16);
    // With KEEP_SIZE the size stays, but the blocks are reserved.
    int g = open("b", O_RDWR | O_CREAT | O_EXCL, 0640);
    assert(g >= 0);
    P(fallocate(g, FALLOC_FL_KEEP_SIZE, 0, 8192));
    P(fstat(g, &st));
    printf("keep size %ld blocks %ld\n", (long)st.st_size, (long)st.st_blocks);
    printf("keep blocks reserved %d\n", st.st_blocks >= 16);
    // A memfd: the same.
    int m = memfd_create("m", 0);
    assert(m >= 0);
    P(fallocate(m, 0, 0, 8192));
    P(fstat(m, &st));
    printf("memfd size %ld blocks %ld\n", (long)st.st_size, (long)st.st_blocks);
    printf("memfd blocks reserved %d\n", st.st_blocks >= 16);
    // Writing one page must not add blocks on top of what was reserved.
    P(pwrite(m, "y", 1, 0));
    P(fstat(m, &st));
    printf("memfd after write blocks %ld\n", (long)st.st_blocks);
    printf("write adds nothing %d\n", st.st_blocks >= 16);
    P(close(m));
    P(close(g));
    P(close(f));
    P(unlink("a"));
    P(unlink("b"));
    P(chdir("/"));
    P(rmdir(d));
    return 0;
}
