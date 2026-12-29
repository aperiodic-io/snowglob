#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <sys/mman.h>
#include <unistd.h>
// What Linux says to mmap flags on a file of an ordinary disk.
static void t(const char *w, int flags, int fd) { errno = 0; void *p = mmap(0, 4096, 3, flags, fd, 0); printf("%s %d\n", w, p == MAP_FAILED ? errno : 0); }
int main(int c, char **v) {
    int f = open(v[1], O_CREAT | O_RDWR, 0600); ftruncate(f, 4096);
    t("sync", 3 | 0x80000, f); t("sync, not validated", 1 | 0x80000, f); t("sync, private", 2 | 0x80000, f);
    t("validated", 3, f); t("validated populate", 3 | 0x8000, f); t("unknown", 3 | 0x200000, f); 
    void *a = mmap(0, 8192, 0, 0x22, -1, 0); munmap(a, 8192); errno = 0; printf("noreplace %d\n", mmap(a, 4096, 3, 3 | 0x100000, f, 0) == MAP_FAILED ? errno : 0);
    t("anonymous", 3 | 0x20, -1); t("anonymous shared", 1 | 0x20, -1);
}
