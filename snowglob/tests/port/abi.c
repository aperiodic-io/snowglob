// Linux reference only. Exercise a real event and stat before reporting the layouts.
#define _GNU_SOURCE
#include <elf.h>
#include <fcntl.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <sys/epoll.h>
#include <sys/eventfd.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <unistd.h>

int main(void) {
    Elf64_Ehdr elf;
    struct stat st;
    int fd = open("/proc/self/exe", O_RDONLY | O_CLOEXEC);
    if (fd < 0 || fstat(fd, &st) || !S_ISREG(st.st_mode) || read(fd, &elf, sizeof elf) != sizeof elf) {
        perror("reading executable");
        return 1;
    }
    close(fd);
    if (elf.e_ident[EI_CLASS] != ELFCLASS64 || elf.e_ident[EI_DATA] != ELFDATA2LSB || sysconf(_SC_PAGESIZE) != 4096) {
        fputs("requires little endian ELF64 and 4 KiB pages\n", stderr);
        return 1;
    }

    int ep = epoll_create1(EPOLL_CLOEXEC);
    int ready = eventfd(1, EFD_CLOEXEC);
    struct epoll_event request = {.events = EPOLLIN, .data.u64 = UINT64_C(0x8123456789abcdef)};
    struct epoll_event answer = {0};
    if (ep < 0 || ready < 0 || epoll_ctl(ep, EPOLL_CTL_ADD, ready, &request) || epoll_wait(ep, &answer, 1, 1000) != 1 ||
        !(answer.events & EPOLLIN) || answer.data.u64 != request.data.u64) {
        fputs("epoll failed to return the full event\n", stderr);
        return 1;
    }
    close(ready);
    close(ep);
    printf("%u %ld %zu %zu %zu %#o %#o %#o %#o\n", (unsigned)elf.e_machine, (long)SYS_mmap, sizeof st, sizeof answer,
           offsetof(struct epoll_event, data), O_DIRECT, O_DIRECTORY, O_NOFOLLOW, O_TMPFILE);
    return 0;
}
