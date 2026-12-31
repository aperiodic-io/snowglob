// What fallocate may reserve and how it is given back. Past RLIMIT_FSIZE nothing is reserved, with the size kept too;
// blocks past the end are freed by ftruncate to the size the file has and by punching them. Compared with this host's
// Linux by `fallocate_keeps_to_the_limit_and_gives_back` (abi.rs).
#include "t.h"
static void sb(const char *what, int f) {
    struct stat s;
    assert(!fstat(f, &s));
    printf("%s: size %ld blocks %ld\n", what, (long)s.st_size, (long)s.st_blocks);
}
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    int f = memfd_create("m", 0);
    P(fallocate(f, FALLOC_FL_KEEP_SIZE, 0, 16384));
    sb("kept, empty", f);
    P(ftruncate(f, 0));
    sb("cut to the same size", f);
    f = memfd_create("n", 0);
    assert(pwrite(f, "x", 1, 0) == 1);
    P(fallocate(f, FALLOC_FL_KEEP_SIZE, 0, 16384));
    P(ftruncate(f, 1));
    sb("cut to the same size", f);
    P(fallocate(f, FALLOC_FL_KEEP_SIZE, 0, 16384));
    P(fallocate(f, FALLOC_FL_KEEP_SIZE | FALLOC_FL_PUNCH_HOLE, 4096, 8192));
    sb("punched in the middle, past the end", f);
    P(fallocate(f, FALLOC_FL_KEEP_SIZE | FALLOC_FL_PUNCH_HOLE, 0, 16384));
    sb("punched all", f);
    char c = 0;
    assert(pread(f, &c, 1, 0) == 1);
    printf("reads %d\n", c);
    signal(SIGXFSZ, SIG_IGN);
    struct rlimit r = {4096, 4096};
    f = memfd_create("o", 0);
    assert(!setrlimit(RLIMIT_FSIZE, &r));
    P(fallocate(f, 0, 0, 16384));
    sb("over the limit", f);
    P(fallocate(f, FALLOC_FL_KEEP_SIZE, 0, 16384));
    sb("over it, size kept", f);
    P(fallocate(f, FALLOC_FL_KEEP_SIZE, 0, 4096));
    sb("within it", f);
    return 0;
}
