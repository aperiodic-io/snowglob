// link, unlink, symlink, readlink, rename and renameat2
#include "t.h"
#include <sys/syscall.h>
static long nlink(const char *p) { struct stat s; return lstat(p, &s) ? -1 : (long)s.st_nlink; }
static int rn2(const char *a, const char *b, unsigned f) { return syscall(SYS_renameat2, AT_FDCWD, a, AT_FDCWD, b, f); }
int main(void) {
    char b[64] = {0};
    struct stat s, t;
    put("a", "A"); put("c", "C");
    R(link("a", "b"));
    R(nlink("a"));
    R(link("a", "b"));
    R(link("nope", "z"));
    MUST(mkdir("d", 0755));
    R(link("d", "d2"));
    R(nlink("d"));
    MUST(mkdir("d/s", 0755));
    R(nlink("d"));
    MUST(stat("a", &s)); MUST(stat("b", &t));
    OK(s.st_ino == t.st_ino);
    R(unlink("a"));
    show("b");
    R(nlink("b"));
    int fd = MUST(open("b", O_RDWR));
    R(unlink("b"));
    R(fstat(fd, &s));
    R(s.st_nlink);
    R(read(fd, b, 10));
    R(symlink("target-name", "l"));
    R(readlink("l", b, sizeof b));
    out("%s\n", b);
    memset(b, 0, sizeof b);
    R(readlink("l", b, 3));
    out("%s\n", b);
    R(readlink("c", b, sizeof b));
    R(lstat("l", &s));
    out("%o %ld\n", s.st_mode, (long)s.st_size);
    R(symlink("x", "l"));
    R(symlink("loop1", "loop2")); R(symlink("loop2", "loop1"));
    R(open("loop1", O_RDONLY));
    R(link("l", "l-hard"));
    R(nlink("l"));
    // rename
    put("p", "P");
    R(rename("p", "c"));
    show("c"); show("p");
    R(rename("nope", "c"));
    R(rename("c", "d"));
    R(rename("d", "c"));
    R(rename("d", "d/s/inside"));
    MUST(mkdir("empty", 0755));
    R(rename("empty", "d"));
    R(rename("empty", "d/s"));
    R(rename("c", "c"));
    put("q", "Q");
    R(rn2("c", "q", RENAME_NOREPLACE));
    R(rn2("c", "q", RENAME_EXCHANGE));
    show("c"); show("q");
    R(rn2("c", "none", RENAME_EXCHANGE));
    R(rn2("c", "q", RENAME_EXCHANGE | RENAME_NOREPLACE));
    MUST(link("q", "q2"));
    R(rename("q", "q2"));
    show("q");
    R(unlink("nope"));
    R(unlink(""));
    R(rename("c", "/proc/x"));
    return 0;
}
