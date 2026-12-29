// error codes for ordinary invalid arguments, one or two per call
#include "t.h"
#include <poll.h>
#include <sys/ioctl.h>
#include <sys/resource.h>
#include <sys/socket.h>
#include <sys/mount.h>
#include <sys/statfs.h>
#include <sys/uio.h>
#include <sys/xattr.h>
#include <termios.h>
#define BAD ((void *)16)
int main(void) {
    char b[64]; struct stat st; int f = MUST(open("f", O_CREAT | O_RDWR, 0644)), p[2]; MUST(pipe(p)); MUST(mkdir("d", 0755));
    R(syscall(9999)); R(syscall(SYS_openat, AT_FDCWD, BAD, O_RDONLY)); R(syscall(SYS_mkdirat, AT_FDCWD, BAD, 0)); R(syscall(SYS_unlinkat, AT_FDCWD, "", 0)); R(syscall(SYS_readlinkat, AT_FDCWD, "f", b, 0)); R(syscall(SYS_getcwd, BAD, 100)); R(syscall(SYS_fstat, f, BAD)); R(syscall(SYS_fstat, -1, &st)); R(syscall(SYS_getdents64, f, b, 64)); int d = MUST(open("d", O_RDONLY)); R(syscall(SYS_getdents64, d, b, 1)); R(syscall(SYS_clock_gettime, CLOCK_MONOTONIC, BAD)); R(syscall(SYS_wait4, -1, 0, 0, 0)); R(syscall(SYS_execve, BAD, 0, 0));
    R(ioctl(f, TCGETS, b)); R(ioctl(p[0], TIOCGWINSZ, b)); R(ioctl(-1, FIONREAD, b)); R(ioctl(f, 0x12345678, 0)); R(isatty(f)); R(fchdir(f)); R(ftruncate(p[0], 0)); R(ftruncate(d, 0)); int ro = MUST(open("f", O_RDONLY)); R(ftruncate(ro, 0)); R(truncate("d", 0)); R(fallocate(ro, 0, 0, 1)); R(fallocate(p[1], 0, 0, 1)); R(write(d, "x", 1)); R(sendto(f, "x", 1, 0, 0, 0)); R(recv(p[0], b, 1, 0)); R(bind(f, (void *)b, 16)); R(listen(-1, 0)); int s = MUST(socket(AF_INET, SOCK_STREAM, 0)); R(send(s, "x", 1, MSG_NOSIGNAL)); R(getpeername(s, (void *)b, &(socklen_t){64})); R(bind(s, (void *)b, 1)); R(accept(s, 0, 0)); R(lseek(s, 0, SEEK_SET));
    R(kill(getpid(), -1)); R(kill(getpid(), 65)); R(syscall(SYS_rt_sigaction, SIGUSR1, 0, 0, 4)); R(getpriority(9, 0)); R(setpriority(PRIO_PROCESS, 99999999, 0)); R(syscall(SYS_sched_getscheduler, 0)); R(syscall(SYS_sched_getscheduler, -1)); R(sched_get_priority_max(SCHED_FIFO)); R(sched_get_priority_max(99)); R(getrusage(5, BAD)); R(syscall(SYS_getrandom, BAD, 8, 0)); R(syscall(SYS_uname, BAD)); R(sethostname("x", -1)); R(chroot("f")); R(mknod("n", S_IFREG | 0644, 0)); R(mknod("n", S_IFREG | 0644, 0)); R(mknod("m", S_IFDIR, 0)); R(getxattr("f", "user.none", b, 64)); R(getxattr("f", "noprefix", b, 64)); R(getxattr("missing", "user.x", b, 64)); struct statfs sf; R(statfs("missing", &sf)); R(statfs("f", &sf)); OK(sf.f_bsize == 4096); R(sf.f_namelen); R(utimensat(AT_FDCWD, "missing", 0, 0)); R(chown("missing", 0, 0)); R(fchmod(-1, 0)); R(fcntl(f, F_SETFL, O_NONBLOCK)); R(fcntl(f, F_SETOWN, getpid())); R(mount("none", "/missing", "tmpfs", 0, 0)); R(umount("d")); R(sync_file_range(f, -1, 0, 0)); PT(posix_fadvise(p[0], 0, 0, 0)); PT(posix_fadvise(f, 0, 0, 0)); struct iovec v = {BAD, 4}; R(writev(f, &v, 1)); R(readv(f, &v, 0)); R(readv(f, &v, 2000)); R(syscall(SYS_close_range, 500, 400, 0)); R(syscall(SYS_close_range, 500, 600, 0));
    return 0;
}
