// A reservation far beyond the room there is is refused at once: looking at each of its pages first held the machine for
// seconds (2^42) to minutes. Compared with this host's Linux by `a_reservation_beyond_the_room_is_refused_at_once`
// (abi.rs); Linux's tmpfs gets a size, ours has the limit of the machine.
#include "t.h"
#include <sys/mount.h>
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    assert(!unshare(CLONE_NEWNS));
    assert(!mount(0, "/", 0, MS_REC | MS_PRIVATE, 0));
    char d[] = "/tmp/tXXXXXX";
    assert(mkdtemp(d));
    // We have no such option, and there the files of the machine have their limit anyway.
    assert(!mount("x", d, "tmpfs", 0, "size=64m") || errno == EINVAL);
    assert(!chdir(d));
    int f = open("a", O_RDWR | O_CREAT, 0600);
    struct timespec a, b;
    clock_gettime(CLOCK_MONOTONIC, &a);
    int r = fallocate(f, FALLOC_FL_KEEP_SIZE, 0, 1L << 42), e = errno;
    clock_gettime(CLOCK_MONOTONIC, &b);
    long ms = (b.tv_sec - a.tv_sec) * 1000 + (b.tv_nsec - a.tv_nsec) / 1000000;
    fprintf(stderr, "2^42: %ld ms\n", ms);
    printf("%d %s, within 2 s %d\n", r, r ? strerrorname_np(e) : "", ms < 2000);
    struct stat s;
    assert(!fstat(f, &s));
    printf("blocks %ld\n", (long)s.st_blocks);
    assert(!close(f) && !unlink("a") && !chdir("/"));
    // Ours may have mounted nothing.
    umount(d);
    assert(!rmdir(d));
    return 0;
}
