// stat fields, utimensat, mtime/ctime updates, umask, statx, access to a trailing slash
#include "t.h"
#include <sys/sysmacros.h>
static int newer(struct timespec a, struct timespec b) {
    return a.tv_sec != b.tv_sec ? a.tv_sec > b.tv_sec : a.tv_nsec > b.tv_nsec;
}
int main(void) {
    struct stat s, t;
    umask(027);
    put("f", "12345");
    R(stat("f", &s));
    out("mode %o size %ld nlink %ld uid %d gid %d\n", s.st_mode, (long)s.st_size, (long)s.st_nlink, s.st_uid, s.st_gid);
    OK(s.st_blksize >= 512);
    OK(s.st_blocks > 0);
    OK(umask(022) == 027);
    struct timespec ts[2] = {{1000000000, 123456789}, {1500000000, 987654321}};
    R(utimensat(AT_FDCWD, "f", ts, 0));
    R(stat("f", &s));
    out("%ld.%09ld %ld.%09ld\n", (long)s.st_atim.tv_sec, s.st_atim.tv_nsec, (long)s.st_mtim.tv_sec, s.st_mtim.tv_nsec);
    ts[0].tv_nsec = UTIME_OMIT; ts[1] = (struct timespec){5, 6};
    R(utimensat(AT_FDCWD, "f", ts, 0));
    R(stat("f", &s));
    out("%ld.%09ld %ld.%09ld\n", (long)s.st_atim.tv_sec, s.st_atim.tv_nsec, (long)s.st_mtim.tv_sec, s.st_mtim.tv_nsec);
    ts[1].tv_nsec = 2000000000;
    R(utimensat(AT_FDCWD, "f", ts, 0));
    R(utimensat(AT_FDCWD, "f", NULL, 0));
    R(stat("f", &s));
    OK(llabs((long long)s.st_mtim.tv_sec - time(NULL)) < 5);
    ms(30);
    int fd = MUST(open("f", O_RDWR));
    MUST(write(fd, "x", 1));
    MUST(fstat(fd, &t));
    OK(newer(t.st_mtim, s.st_mtim) && newer(t.st_ctim, s.st_ctim));
    ms(30);
    MUST(fchmod(fd, 0600));
    MUST(fstat(fd, &s));
    OK(!newer(s.st_mtim, t.st_mtim) && newer(s.st_ctim, t.st_ctim));
    MUST(mkdir("d", 0755));
    MUST(stat("d", &s)); ms(30); put("d/x", ""); MUST(stat("d", &t));
    OK(newer(t.st_mtim, s.st_mtim));
    R(stat("f/", &s));
    R(stat("d/", &s));
    R(stat("d/../f", &s));
    R(stat("missing/../f", &s));
    R(stat("/dev/null", &s));
    out("%o %d,%d\n", s.st_mode, major(s.st_rdev), minor(s.st_rdev));
    struct statx x;
    R(statx(AT_FDCWD, "f", 0, STATX_BASIC_STATS, &x));
    out("%o %lld\n", x.stx_mode, (long long)x.stx_size);
    OK((x.stx_mask & STATX_BASIC_STATS) == STATX_BASIC_STATS);
    R(fstatat(fd, "", &s, AT_EMPTY_PATH));
    R(fstatat(fd, "", &s, 0));
    R(fstatat(AT_FDCWD, "f", &s, 0x40000000));
    return 0;
}
