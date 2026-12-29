// O_TMPFILE, memfd, fallocate, sendfile, copy_file_range, fsync, SEEK_HOLE bounds, /dev/full
#include "t.h"
#include <sys/sendfile.h>
int main(void) {
    char b[64] = {0};
    int m = MUST(memfd_create("m", MFD_CLOEXEC));
    R(write(m, "memory", 6));
    R(pread(m, b, 10, 0));
    out("%s\n", b);
    R(ftruncate(m, 100)); R(lseek(m, 0, SEEK_END));
    put("a", "0123456789");
    int a = MUST(open("a", O_RDWR));
    int d = MUST(open("d", O_RDWR | O_CREAT, 0644));
    off_t o = 2;
    R(sendfile(d, a, &o, 5));
    R(o);
    R(lseek(a, 0, SEEK_CUR));
    R(sendfile(d, a, NULL, 100));
    show("d");
    off_t i = 1, q = 0;
    R(copy_file_range(a, &i, d, &q, 3, 0));
    out("%ld %ld\n", (long)i, (long)q);
    show("d");
    R(fallocate(a, 0, 0, 20));
    R(lseek(a, 0, SEEK_END));
    R(fallocate(a, FALLOC_FL_KEEP_SIZE, 0, 100));
    R(lseek(a, 0, SEEK_END));
    R(fallocate(a, 0, 0, 0));
    R(posix_fallocate(a, 0, 30));
    R(lseek(a, 0, SEEK_END));
    R(lseek(a, 0, SEEK_DATA));
    R(lseek(a, 30, SEEK_DATA));
    R(lseek(a, 0, SEEK_HOLE) > 0);
    R(fsync(a)); R(fdatasync(a)); R(fsync(-1));
    int p[2]; MUST(pipe(p));
    R(fsync(p[0]));
    int full = MUST(open("/dev/full", O_RDWR));
    R(write(full, "x", 1));
    R(read(full, b, 4));
    int z = MUST(open("/dev/zero", O_RDONLY));
    memset(b, 1, sizeof b);
    R(read(z, b, sizeof b));
    int sum = 0; for (int k = 0; k < 64; k++) sum += b[k];
    R(sum);
    int n = MUST(open("/dev/null", O_RDWR));
    R(write(n, b, 64)); R(read(n, b, 64));
    int r = MUST(open("/dev/urandom", O_RDONLY));
    R(read(r, b, 64));
    return 0;
}
