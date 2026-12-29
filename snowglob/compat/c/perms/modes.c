// permission checks as an unprivileged user, and what root may still not do
#include "t.h"
int main(void) {
    umask(0);
    put("secret", "s"); chmod("secret", 0600);
    put("ro", "r"); chmod("ro", 0444);
    put("noexec", "#!/x\n"); chmod("noexec", 0644);
    MUST(mkdir("closed", 0700)); put("closed/f", "x");
    MUST(mkdir("listonly", 0744)); put("listonly/f", "x");
    MUST(mkdir("searchonly", 0711)); put("searchonly/f", "x"); chmod("searchonly/f", 0644);
    MUST(mkdir("sticky", 0777)); MUST(chmod("sticky", 01777)); put("sticky/rootfile", "x");
    MUST(mkdir("open", 0777));
    out("-- root\n");
    E(open("ro", O_RDWR));
    R(access("noexec", X_OK));
    char *a[] = {"x", 0};
    R(execv("noexec", a));
    pid_t p = MUST(fork());
    if (!p) {
        MUST(setgid(1000)); MUST(setuid(1000));
        out("-- uid 1000\n");
        R(open("secret", O_RDONLY));
        E(open("ro", O_RDONLY)); R(open("ro", O_WRONLY));
        R(open("closed/f", O_RDONLY)); R(open("closed", O_RDONLY));
        E(open("listonly", O_RDONLY)); R(open("listonly/f", O_RDONLY));
        R(open("searchonly", O_RDONLY)); E(open("searchonly/f", O_RDONLY));
        R(open("new", O_CREAT | O_WRONLY, 0644));
        R(mkdir("new", 0755)); R(unlink("ro")); R(rename("ro", "open/ro"));
        R(unlink("sticky/rootfile")); R(rename("sticky/rootfile", "sticky/x"));
        E(open("sticky/mine", O_CREAT | O_WRONLY, 0600)); R(unlink("sticky/mine"));
        R(chmod("ro", 0777)); R(chown("ro", 1000, 1000));
        E(open("open/mine", O_CREAT | O_WRONLY, 0000));
        R(open("open/mine", O_RDONLY));
        R(chmod("open/mine", 0400)); E(open("open/mine", O_RDONLY));
        R(chown("open/mine", 0, -1)); R(chown("open/mine", -1, 0)); R(chown("open/mine", 1000, 1000));
        R(access("secret", F_OK)); R(access("secret", R_OK)); R(access("ro", W_OK));
        struct timespec ts[2] = {{1, 0}, {1, 0}};
        R(utimensat(AT_FDCWD, "ro", ts, 0)); R(utimensat(AT_FDCWD, "ro", NULL, 0));
        R(chroot("/")); R(kill(1, 0)); R(sethostname("x", 1));
        R(setuid(0)); R(setgid(0));
        _exit(0);
    }
    reap("child", p);
    struct stat s;
    R(stat("open/mine", &s)); out("%d:%d %o\n", s.st_uid, s.st_gid, s.st_mode);
    return 0;
}
