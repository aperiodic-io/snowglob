// unknown flags and advice values are rejected, not ignored; a bad pointer is EFAULT
#include "t.h"
#include <sys/epoll.h>
#include <sys/eventfd.h>
#include <sys/socket.h>
int main(void) {
    int p[2]; char *m = mmap(0, 4096, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    R(pipe2(p, 0x7)); R(madvise(m, 4096, 12345)); R(mremap(m, 4096, 0, 0)); R(epoll_create1(1)); R(epoll_create(0)); R(eventfd(0, 0x10));
    R(memfd_create("x", 0x8000)); R(socket(AF_UNIX, SOCK_STREAM | 0x100, 0)); R(mprotect(m, 4096, 0x100)); R(msync(m, 4096, 0x100));
    R(dup3(1, 20, 1)); R(linkat(AT_FDCWD, "a", AT_FDCWD, "b", 1)); R(syscall(SYS_getrandom, m, 8, 0x100)); R(syscall(SYS_renameat2, AT_FDCWD, "a", AT_FDCWD, "b", 0x100));
    R(syscall(SYS_nanosleep, (void *)16, 0));
    return 0;
}
