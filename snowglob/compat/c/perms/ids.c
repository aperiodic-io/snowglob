// uid/gid calls, saved ids, supplementary groups, set-id bits and inheritance
#include "t.h"
#include <grp.h>
static void ids(void) {
    uid_t r, e, s; gid_t a, b, c;
    getresuid(&r, &e, &s); getresgid(&a, &b, &c);
    out("uid %d %d %d gid %d %d %d\n", r, e, s, a, b, c);
}
int main(void) {
    ids();
    pid_t p = MUST(fork());
    if (!p) {
        gid_t g[4] = {5, 6, 1000}, h[8] = {0};
        R(setgroups(3, g)); R(getgroups(0, NULL)); R(getgroups(8, h)); out("%d %d %d\n", h[0], h[1], h[2]);
        R(getgroups(1, h));
        R(setresgid(100, 101, 102)); R(setresuid(1000, 1001, 1002)); ids();
        R(setuid(1002)); ids();
        R(seteuid(1000)); ids();
        R(setresuid(1002, 1002, 1002)); ids();
        R(setresuid(-1, 1000, -1));

        _exit(0);
    }
    reap("child", p);
    p = MUST(fork());
    if (!p) { R(seteuid(1000)); ids(); R(seteuid(0)); ids(); R(setuid(1000)); ids(); R(seteuid(0)); _exit(0); }
    reap("child", p);
    struct stat s;
    umask(0);
    put("f", "x"); MUST(chmod("f", 06755)); MUST(stat("f", &s)); out("%o\n", s.st_mode);
    MUST(chown("f", 5, 6)); MUST(stat("f", &s)); out("%d %d %o\n", s.st_uid, s.st_gid, s.st_mode);
    MUST(mkdir("g", 0777)); MUST(chown("g", 0, 77)); MUST(chmod("g", 02777));
    put("g/f", "x"); MUST(stat("g/f", &s)); out("file gid %d\n", s.st_gid);
    MUST(mkdir("g/d", 0755)); MUST(stat("g/d", &s)); out("dir gid %d mode %o\n", s.st_gid, s.st_mode);
    put("w", "x"); MUST(chmod("w", 06777));
    p = MUST(fork());
    if (!p) { MUST(setuid(1000)); int fd = MUST(open("w", O_WRONLY)); MUST(write(fd, "y", 1)); _exit(0); }
    reap("writer", p);
    MUST(stat("w", &s)); out("after write by another user %o\n", s.st_mode);
    MUST(symlink("f", "l")); R(lchown("l", 9, 9)); MUST(stat("f", &s)); R(s.st_uid); MUST(lstat("l", &s)); R(s.st_uid);
    R(chmod("nope", 0)); R(fchmodat(AT_FDCWD, "f", 0644, 0));
    return 0;
}
