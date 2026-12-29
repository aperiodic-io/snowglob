// open(2): creation, exclusivity, truncation, append, directory and symlink flags
#include "t.h"
int main(void) {
    char b[32] = {0};
    int fd = MUST(open("a", O_RDWR | O_CREAT | O_EXCL, 0600));
    R(write(fd, "hello", 5));
    R(lseek(fd, 0, SEEK_CUR));
    R(open("a", O_RDWR | O_CREAT | O_EXCL, 0600));
    int ap = MUST(open("a", O_WRONLY | O_APPEND));
    R(lseek(ap, 0, SEEK_SET));
    R(write(ap, " world", 6));
    R(lseek(ap, 0, SEEK_CUR));
    R(pread(fd, b, sizeof b, 0));
    out("%s\n", b);
    R(read(ap, b, 1));
    int ro = MUST(open("a", O_RDONLY));
    R(write(ro, "x", 1));
    OK((fcntl(ap, F_GETFL) & (O_ACCMODE | O_APPEND)) == (O_WRONLY | O_APPEND));
    OK((fcntl(ro, F_GETFL) & O_ACCMODE) == O_RDONLY);
    E(open("a", O_WRONLY | O_TRUNC));
    struct stat st;
    R(stat("a", &st));
    R(st.st_size);
    R(open("missing", O_RDONLY));
    R(open("missing/x", O_RDONLY | O_CREAT, 0600));
    R(open("a/x", O_RDONLY));
    R(open("a", O_RDONLY | O_DIRECTORY));
    R(open(".", O_WRONLY));
    E(open(".", O_RDONLY | O_DIRECTORY));
    R(open("", O_RDONLY));
    R(symlink("a", "l"));
    R(open("l", O_RDONLY | O_NOFOLLOW));
    E(open("l", O_RDONLY));
    R(symlink("gone", "dangling"));
    R(open("dangling", O_RDONLY));
    R(open("dangling", O_WRONLY | O_CREAT | O_EXCL, 0600));
    E(open("dangling", O_WRONLY | O_CREAT, 0600));
    E(open("gone", O_RDONLY));
    int p = MUST(open("a", O_PATH));
    R(read(p, b, 1));
    R(fstat(p, &st));
    return 0;
}
