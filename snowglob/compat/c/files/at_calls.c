// openat, mkdirat, unlinkat, linkat, symlinkat, readlinkat, faccessat with a directory fd
#include "t.h"
int main(void) {
    char b[64] = {0};
    MUST(mkdir("d", 0755));
    int d = MUST(open("d", O_RDONLY | O_DIRECTORY));
    int f = MUST(openat(d, "f", O_CREAT | O_RDWR, 0644));
    R(write(f, "data", 4));
    show("d/f");
    R(mkdirat(d, "sub", 0700));
    R(symlinkat("f", d, "ln"));
    R(readlinkat(d, "ln", b, sizeof b));
    out("%s\n", b);
    R(linkat(d, "f", AT_FDCWD, "outside", 0));
    show("outside");
    R(linkat(d, "ln", d, "ln-hard", 0));
    R(linkat(d, "ln", d, "f-hard", AT_SYMLINK_FOLLOW));
    struct stat s;
    R(fstatat(d, "ln-hard", &s, AT_SYMLINK_NOFOLLOW)); OK(S_ISLNK(s.st_mode));
    R(fstatat(d, "f-hard", &s, AT_SYMLINK_NOFOLLOW)); OK(S_ISREG(s.st_mode));
    R(renameat(d, "f", AT_FDCWD, "moved"));
    R(faccessat(d, "f", F_OK, 0));
    R(faccessat(d, "sub", R_OK | W_OK | X_OK, 0));
    R(faccessat(d, "ln", F_OK, 0));
    R(unlinkat(d, "sub", 0));
    R(unlinkat(d, "sub", AT_REMOVEDIR));
    R(unlinkat(d, "ln", AT_REMOVEDIR));
    R(unlinkat(d, "ln", 0));
    R(unlinkat(d, "ln", 0x4000));
    R(openat(f, "x", O_RDONLY));
    R(openat(999, "x", O_RDONLY));
    E(openat(999, "/tmp/t/moved", O_RDONLY));
    R(mkdirat(d, "/tmp/t/abs", 0755));
    R(rename("d", "e"));
    E(openat(d, "f-hard", O_RDONLY));
    return 0;
}
