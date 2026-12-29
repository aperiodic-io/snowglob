// What becomes of the set-id bits of a file after calls that fail, or change nothing, or write, by its owner who may not keep them, as
// Linux 6.18 does it. Root first gives the file away and becomes its owner; anybody else is its owner already. K9 of the second outside
// review; `set_id_bits_after_calls` in abi.rs.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>
static char f[64];
static void fresh(void) {
    unlink(f);
    close(open(f, O_CREAT | O_WRONLY, 0755));
    chmod(f, 06755);
}
static void show(const char *what, long r) {
    int e = errno;
    struct stat st;
    stat(f, &st);
    printf("%s: %ld %s, mode %o\n", what, r, r < 0 ? strerrorname_np(e) : "", st.st_mode & 07777);
}
int main(void) {
    setbuf(stdout, 0);
    char dir[] = "/tmp/sbXXXXXX";
    if (!mkdtemp(dir)) return 1;
    snprintf(f, sizeof f, "%s/f", dir);
    if (geteuid() == 0 && (chown(dir, 4242, 4242) || setgid(4242) || setuid(4242))) return 1;
    int fd;
    fresh(); fd = open(f, O_WRONLY); errno = 0; show("write from a bad address", write(fd, (void *)8, 4)); close(fd);
    fresh(); errno = 0; show("truncate to -1", truncate(f, -1));
    fresh(); fd = open(f, O_RDONLY); errno = 0; show("ftruncate of a read-only descriptor", ftruncate(fd, 0)); close(fd);
    fresh(); errno = 0; show("chown to root", chown(f, 0, 0));
    fresh(); errno = 0; show("chown to its own ids", chown(f, getuid(), getgid()));
    fresh(); fd = open(f, O_WRONLY); errno = 0; show("fallocate with mode 99", fallocate(fd, 99, 0, 10)); close(fd);
    fresh(); fd = open(f, O_WRONLY); errno = 0; show("pwrite at -1", pwrite(fd, "x", 1, -1)); close(fd);
    fresh(); fd = open(f, O_WRONLY); errno = 0; show("write of 0 bytes", write(fd, "x", 0)); close(fd);
    fresh(); fd = open(f, O_WRONLY); errno = 0; show("write of 1 byte", write(fd, "x", 1)); close(fd);
    fresh(); errno = 0; show("truncate to 5", truncate(f, 5));
    unlink(f);
    rmdir(dir);
    return 0;
}
