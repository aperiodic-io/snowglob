// gate (train 4, item 4): RLIMIT_FSIZE for sendfile and copy_file_range. The security property is that nothing is written
// past the limit; the conformance question is that SIGXFSZ fires exactly when Linux fires it -- only when the offset is
// already at the limit (a partial write that is merely clamped sends no signal). Counts the signal across the boundary and
// compares with this host's Linux by `file_size_limit` (abi.rs).
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/resource.h>
#include <sys/sendfile.h>
#include <unistd.h>
static volatile sig_atomic_t xfsz;
static void on(int s) { (void)s; xfsz++; }
static int src_of(long n) {
    int fd = open("/tmp/fz.src", O_RDWR | O_CREAT | O_TRUNC, 0600);
    static char buf[8000];
    memset(buf, 'x', sizeof buf);
    write(fd, buf, n);
    lseek(fd, 0, SEEK_SET);
    return fd;
}
int main(void) {
    signal(SIGXFSZ, on);
    struct rlimit rl = {1000, 1000};
    setrlimit(RLIMIT_FSIZE, &rl);
    // sendfile across the boundary: 1000 of 4000 fit, the rest is refused; the second call starts at the limit.
    {
        xfsz = 0;
        int src = src_of(4000);
        int dst = open("/tmp/fz.d1", O_RDWR | O_CREAT | O_TRUNC, 0600);
        errno = 0; long n1 = sendfile(dst, src, NULL, 4000); int e1 = errno;
        printf("sendfile1 n=%ld efbig=%d xfsz=%d\n", n1, e1 == EFBIG, (int)xfsz);
        errno = 0; long n2 = sendfile(dst, src, NULL, 4000); int e2 = errno;
        printf("sendfile2 n=%ld efbig=%d xfsz=%d\n", n2, e2 == EFBIG, (int)xfsz);
        close(src); close(dst); unlink("/tmp/fz.d1");
    }
    // copy_file_range across the boundary: likewise.
    {
        xfsz = 0;
        int src = src_of(4000);
        int dst = open("/tmp/fz.d2", O_RDWR | O_CREAT | O_TRUNC, 0600);
        loff_t io = 0, oo = 0;
        errno = 0; long n1 = copy_file_range(src, &io, dst, &oo, 4000, 0); int e1 = errno;
        printf("cfr1 n=%ld efbig=%d xfsz=%d\n", n1, e1 == EFBIG, (int)xfsz);
        errno = 0; long n2 = copy_file_range(src, &io, dst, &oo, 4000, 0); int e2 = errno;
        printf("cfr2 n=%ld efbig=%d xfsz=%d\n", n2, e2 == EFBIG, (int)xfsz);
        close(src); close(dst); unlink("/tmp/fz.d2");
    }
    unlink("/tmp/fz.src");
    return 0;
}
