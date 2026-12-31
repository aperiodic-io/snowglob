// When a read leaves atime alone, and when it moves it although it gets nothing. Compared with this host's Linux by
// `atime_moves_only_where_linux_moves_it` (abi.rs): a backup that reads with O_NOATIME, or through a read-only mount,
// must leave no trace.
#include "t.h"
#include <sys/mount.h>
static char b[64];
static void old(void) { struct timespec ts[2] = {{100, 0}, {200, 0}}; assert(!utimensat(AT_FDCWD, "t/a", ts, 0)); }
static void say(const char *what, const char *p) {
    struct stat s;
    assert(!stat(p, &s));
    printf("%s: moved %d\n", what, s.st_atim.tv_sec != 100);
}
static void rd(const char *p, int flags, off_t at) {
    int f = open(p, O_RDONLY | flags);
    assert(f >= 0);
    assert(pread(f, b, 5, at) >= 0);
    close(f);
}
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    assert(!unshare(CLONE_NEWNS));
    assert(!mount(0, "/", 0, MS_REC | MS_PRIVATE, 0));
    char d[] = "/tmp/tXXXXXX";
    assert(mkdtemp(d));
    assert(!chdir(d));
    assert(!mkdir("t", 0755) && !mount("x", "t", "tmpfs", 0, 0));
    int f = open("t/a", O_RDWR | O_CREAT, 0640);
    assert(write(f, "hello", 5) == 5);
    close(f);
    old(); rd("t/a", 0, 0); say("plain", "t/a");
    old(); rd("t/a", O_NOATIME, 0); say("O_NOATIME", "t/a");
    old(); rd("t/a", 0, 5); say("at the end", "t/a");
    old(); rd("t/a", 0, 100); say("past the end", "t/a");
    old();
    f = open("t/a", O_RDONLY);
    assert(!fcntl(f, F_SETFL, O_NOATIME));
    assert(read(f, b, 5) == 5);
    close(f);
    say("O_NOATIME set later", "t/a");
    f = open("t/empty", O_RDWR | O_CREAT, 0640);
    close(f);
    struct timespec ts[2] = {{100, 0}, {200, 0}};
    assert(!utimensat(AT_FDCWD, "t/empty", ts, 0));
    rd("t/empty", 0, 0); say("empty file", "t/empty");
    assert(!mkdir("ro", 0755) && !mount("t", "ro", 0, MS_BIND, 0));
    assert(!mount(0, "ro", 0, MS_BIND | MS_REMOUNT | MS_RDONLY, 0));
    old(); rd("ro/a", 0, 0); say("read-only mount", "t/a");
    old(); rd("t/a", 0, 0); say("the same file beside it", "t/a");
    assert(!mount(0, "ro", 0, MS_BIND | MS_REMOUNT | MS_NOATIME, 0));
    old(); rd("ro/a", 0, 0); say("noatime mount", "t/a");
    assert(!umount("ro") && !umount("t"));
    assert(!rmdir("ro") && !rmdir("t") && !chdir("/") && !rmdir(d));
    return 0;
}
