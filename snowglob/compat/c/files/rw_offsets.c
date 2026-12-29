// lseek, sparse files, pread/pwrite, readv/writev, ftruncate, shared offsets after dup and fork
#include "t.h"
#include <sys/uio.h>
int main(void) {
    char b[64];
    int fd = MUST(open("f", O_RDWR | O_CREAT, 0644));
    R(lseek(fd, 100000, SEEK_SET));
    R(write(fd, "end", 3));
    R(lseek(fd, 0, SEEK_END));
    R(pread(fd, b, 8, 99998));
    for (int i = 0; i < 5; i++) out("%d ", b[i]);
    out("\n");
    R(pread(fd, b, 8, 200000));
    R(pwrite(fd, "head", 4, 0));
    R(lseek(fd, 0, SEEK_CUR));
    R(lseek(fd, -1, SEEK_SET));
    R(lseek(fd, -200000, SEEK_CUR));
    R(lseek(fd, 0, 99));
    R(ftruncate(fd, 6));
    R(lseek(fd, 0, SEEK_END));
    R(ftruncate(fd, 10));
    R(pread(fd, b, sizeof b, 0));
    for (int i = 0; i < 10; i++) out("%02x", (unsigned char)b[i]);
    out("\n");
    R(ftruncate(fd, -1));
    R(truncate("nope", 0));
    struct iovec v[3] = {{"ab", 2}, {"", 0}, {"cdef", 4}};
    R(lseek(fd, 0, SEEK_SET));
    R(writev(fd, v, 3));
    char x[3] = {0}, y[10] = {0};
    struct iovec w[2] = {{x, 2}, {y, 9}};
    R(preadv(fd, w, 2, 0));
    out("%s|%.4s\n", x, y);
    R(writev(fd, v, -1));
    R(writev(fd, v, 0));
    int d = MUST(dup(fd));
    R(lseek(d, 3, SEEK_SET));
    R(lseek(fd, 0, SEEK_CUR));
    pid_t p = MUST(fork());
    if (!p) { lseek(fd, 7, SEEK_SET); _exit(0); }
    reap("child", p);
    R(lseek(fd, 0, SEEK_CUR));
    int other = MUST(open("f", O_RDONLY));
    R(lseek(other, 0, SEEK_CUR));
    int pi[2];
    MUST(pipe(pi));
    R(lseek(pi[0], 0, SEEK_CUR));
    R(pread(pi[0], b, 1, 0));
    R(read(fd, b, 0));
    R(read(-1, b, 1));
    R(write(fd, (void *)8, 4));
    R(read(fd, (void *)8, 4));
    return 0;
}
