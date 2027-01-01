// When a read leaves atime alone, and when it moves it although it gets nothing. Compared with this host's Linux by
// `atime_moves_only_where_linux_moves_it` (abi.rs): a backup that reads with O_NOATIME, or through a read-only mount,
// must leave no trace. The same holds for mmap, sendfile, splice and copy_file_range; relatime leaves an atime that is ahead
// of mtime, ctime and now.
#include "t.h"
#include <sys/mount.h>
#include <sys/sendfile.h>
static char b[64];
// The atime a case starts from: behind mtime (relatime moves it), or ahead of mtime, ctime and now (relatime leaves it).
static time_t was = 100;
static void set(time_t at) {
    was = at;
    struct timespec ts[2] = {{at, 0}, {200, 0}};
    assert(!utimensat(AT_FDCWD, "t/a", ts, 0));
}
static void old(void) { set(100); }
static void ahead(void) { set(time(0) + 3600); }
static void say(const char *what, const char *p) {
    struct stat s;
    assert(!stat(p, &s));
    printf("%s: moved %d\n", what, s.st_atim.tv_sec != was);
}
static void rd(const char *p, int flags, off_t at) {
    int f = open(p, O_RDONLY | flags);
    assert(f >= 0);
    assert(pread(f, b, 5, at) >= 0);
    close(f);
}
static void mmap_at(const char *p, int flags, int prot, int read) {
    int f = open(p, O_RDONLY | flags);
    assert(f >= 0);
    void *m = mmap(0, 4096, prot, MAP_PRIVATE, f, 0);
    assert(m != MAP_FAILED);
    if (read) {
        volatile char c = *(volatile char *)m;
        (void)c;
    }
    assert(!munmap(m, 4096));
    close(f);
}
static void mmap_rd(const char *p, int flags) { mmap_at(p, flags, PROT_READ, 1); }
// A shared mapping, written through where the file is open for writing; or one that is refused, which leaves atime.
static void mmap_shared(const char *p, int flags, int prot, int err) {
    int f = open(p, flags);
    assert(f >= 0);
    void *m = mmap(0, 4096, prot, MAP_SHARED, f, 0);
    if (err) {
        assert(m == MAP_FAILED && errno == err);
    } else {
        assert(m != MAP_FAILED);
        if (prot & PROT_WRITE) ((volatile char *)m)[1] = 'e';
        assert(!munmap(m, 4096));
    }
    close(f);
}
// Into a pipe that is full, without waiting, or into a pipe that has room: says what the call gave.
static void to_pipe(const char *p, int send, off_t at, size_t len, int full) {
    int in = open(p, O_RDONLY);
    assert(in >= 0);
    int pp[2];
    assert(!pipe2(pp, O_NONBLOCK));
    static char fill[65536];
    if (full) while (write(pp[1], fill, sizeof fill) > 0) {}
    off_t off = at;
    errno = 0;
    ssize_t r = send ? sendfile(pp[1], in, &off, len) : splice(in, &off, pp[1], 0, len, SPLICE_F_NONBLOCK);
    printf("%s %zu bytes at %ld into a%s pipe: %zd %s\n", send ? "sendfile" : "splice", len, (long)at, full ? " full" : "", r,
           r < 0 ? strerror(errno) : "");
    close(pp[0]);
    close(pp[1]);
    close(in);
}
// Into a socket that is full, without waiting: Linux reads before it finds that, and so moves atime.
static void to_sock(const char *p, size_t len) {
    int in = open(p, O_RDONLY);
    assert(in >= 0);
    int sv[2];
    assert(!socketpair(AF_UNIX, SOCK_STREAM | SOCK_NONBLOCK, 0, sv));
    static char fill[65536];
    while (write(sv[0], fill, sizeof fill) > 0) {}
    off_t off = 0;
    errno = 0;
    ssize_t r = sendfile(sv[0], in, &off, len);
    printf("sendfile %zu bytes into a full socket: %zd %s\n", len, r, r < 0 ? strerror(errno) : "");
    close(sv[0]);
    close(sv[1]);
    close(in);
}
// A memfd is on no mount the guest sees; Linux's internal one has no relatime, so atime is strict there.
static void memfd_case(const char *what, int how) {
    int f = memfd_create("a", 0);
    assert(f >= 0 && write(f, "hello", 5) == 5);
    struct timespec ts[2] = {{time(0) + 3600, 0}, {200, 0}};
    assert(!futimens(f, ts));
    if (how == 0) assert(pread(f, b, 5, 0) == 5);
    if (how == 1) {
        void *m = mmap(0, 4096, PROT_READ, MAP_SHARED, f, 0);
        assert(m != MAP_FAILED && !munmap(m, 4096));
    }
    struct stat s;
    assert(!fstat(f, &s));
    printf("memfd, atime ahead: %s: moved %d\n", what, s.st_atim.tv_sec != ts[0].tv_sec);
    close(f);
}
static void sendfile_at(const char *p, int flags, off_t at, size_t len, ssize_t want) {
    int in = open(p, O_RDONLY | flags);
    assert(in >= 0);
    int out = open("t/out", O_RDWR | O_CREAT | O_TRUNC, 0640);
    assert(out >= 0);
    off_t off = at;
    assert(sendfile(out, in, &off, len) == want);
    close(out);
    close(in);
    assert(!unlink("t/out"));
}
static void sendfile_rd(const char *p, int flags) { sendfile_at(p, flags, 0, 5, 5); }
static void splice_at(const char *p, int flags, off_t at, size_t len, ssize_t want) {
    int in = open(p, O_RDONLY | flags);
    assert(in >= 0);
    int pp[2];
    assert(!pipe(pp));
    off_t off = at;
    assert(splice(in, &off, pp[1], 0, len, 0) == want);
    close(pp[0]);
    close(pp[1]);
    close(in);
}
static void splice_rd(const char *p, int flags) { splice_at(p, flags, 0, 5, 5); }
static void cfr_at(const char *p, int flags, off_t at, size_t len, ssize_t want) {
    int in = open(p, O_RDONLY | flags);
    assert(in >= 0);
    int out = open("t/out", O_RDWR | O_CREAT | O_TRUNC, 0640);
    assert(out >= 0);
    off_t off = at;
    assert(copy_file_range(in, &off, out, 0, len, 0) == want);
    close(out);
    close(in);
    assert(!unlink("t/out"));
}
static void cfr_rd(const char *p, int flags) { cfr_at(p, flags, 0, 5, 5); }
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
    old(); mmap_rd("t/a", 0); say("mmap", "t/a");
    old(); mmap_rd("t/a", O_NOATIME); say("mmap O_NOATIME", "t/a");
    old(); sendfile_rd("t/a", 0); say("sendfile", "t/a");
    old(); sendfile_rd("t/a", O_NOATIME); say("sendfile O_NOATIME", "t/a");
    old(); splice_rd("t/a", 0); say("splice", "t/a");
    old(); splice_rd("t/a", O_NOATIME); say("splice O_NOATIME", "t/a");
    old(); cfr_rd("t/a", 0); say("copy_file_range", "t/a");
    old(); cfr_rd("t/a", O_NOATIME); say("copy_file_range O_NOATIME", "t/a");
    old(); mmap_at("t/a", 0, PROT_NONE, 0); say("mmap PROT_NONE", "t/a");
    old(); sendfile_at("t/a", 0, 0, 0, 0); say("sendfile zero", "t/a");
    old(); sendfile_at("t/a", 0, 100, 5, 0); say("sendfile past the end", "t/a");
    old(); splice_at("t/a", 0, 0, 0, 0); say("splice zero", "t/a");
    old(); splice_at("t/a", 0, 100, 5, 0); say("splice past the end", "t/a");
    old(); cfr_at("t/a", 0, 0, 0, 0); say("copy_file_range zero", "t/a");
    old(); cfr_at("t/a", 0, 100, 5, 0); say("copy_file_range past the end", "t/a");
    old(); mmap_shared("t/a", O_RDONLY, PROT_READ, 0); say("mmap MAP_SHARED", "t/a");
    old(); mmap_shared("t/a", O_RDWR, PROT_READ | PROT_WRITE, 0); say("mmap MAP_SHARED written", "t/a");
    old(); mmap_shared("t/a", O_RDONLY | O_NOATIME, PROT_READ, 0); say("mmap MAP_SHARED O_NOATIME", "t/a");
    old(); mmap_shared("t/a", O_RDONLY, PROT_READ | PROT_WRITE, EACCES); say("mmap MAP_SHARED refused", "t/a");
    old(); to_pipe("t/a", 1, 0, 0, 0); say("sendfile 0 at 0 into a pipe", "t/a");
    old(); to_pipe("t/a", 1, 0, 5, 0); say("sendfile 5 at 0 into a pipe", "t/a");
    old(); to_pipe("t/a", 1, 100, 0, 0); say("sendfile 0 at 100 into a pipe", "t/a");
    old(); to_pipe("t/a", 1, 100, 5, 0); say("sendfile 5 at 100 into a pipe", "t/a");
    old(); to_pipe("t/a", 1, 0, 0, 1); say("sendfile 0 at 0 into a full pipe", "t/a");
    old(); to_pipe("t/a", 1, 0, 5, 1); say("sendfile 5 at 0 into a full pipe", "t/a");
    old(); to_pipe("t/a", 1, 100, 0, 1); say("sendfile 0 at 100 into a full pipe", "t/a");
    old(); to_pipe("t/a", 1, 100, 5, 1); say("sendfile 5 at 100 into a full pipe", "t/a");
    old(); to_pipe("t/a", 0, 0, 0, 0); say("splice 0 at 0 into a pipe", "t/a");
    old(); to_pipe("t/a", 0, 0, 5, 0); say("splice 5 at 0 into a pipe", "t/a");
    old(); to_pipe("t/a", 0, 100, 0, 0); say("splice 0 at 100 into a pipe", "t/a");
    old(); to_pipe("t/a", 0, 100, 5, 0); say("splice 5 at 100 into a pipe", "t/a");
    old(); to_pipe("t/a", 0, 0, 0, 1); say("splice 0 at 0 into a full pipe", "t/a");
    old(); to_pipe("t/a", 0, 0, 5, 1); say("splice 5 at 0 into a full pipe", "t/a");
    old(); to_pipe("t/a", 0, 100, 0, 1); say("splice 0 at 100 into a full pipe", "t/a");
    old(); to_pipe("t/a", 0, 100, 5, 1); say("splice 5 at 100 into a full pipe", "t/a");
    old(); to_sock("t/a", 5); say("sendfile 5 into a full socket", "t/a");
    old(); to_sock("t/a", 0); say("sendfile 0 into a full socket", "t/a");
    ahead(); rd("t/a", 0, 0); say("relatime, atime ahead: read", "t/a");
    ahead(); mmap_rd("t/a", 0); say("relatime, atime ahead: mmap", "t/a");
    ahead(); mmap_shared("t/a", O_RDONLY, PROT_READ, 0); say("relatime, atime ahead: mmap MAP_SHARED", "t/a");
    ahead(); sendfile_rd("t/a", 0); say("relatime, atime ahead: sendfile", "t/a");
    ahead(); splice_rd("t/a", 0); say("relatime, atime ahead: splice", "t/a");
    ahead(); cfr_rd("t/a", 0); say("relatime, atime ahead: copy_file_range", "t/a");
    memfd_case("read", 0);
    memfd_case("mmap", 1);
    assert(!mkdir("ro", 0755) && !mount("t", "ro", 0, MS_BIND, 0));
    assert(!mount(0, "ro", 0, MS_BIND | MS_REMOUNT | MS_RDONLY, 0));
    old(); rd("ro/a", 0, 0); say("read-only mount", "t/a");
    old(); rd("t/a", 0, 0); say("the same file beside it", "t/a");
    old(); mmap_rd("ro/a", 0); say("mmap read-only mount", "t/a");
    old(); sendfile_rd("ro/a", 0); say("sendfile read-only mount", "t/a");
    old(); splice_rd("ro/a", 0); say("splice read-only mount", "t/a");
    old(); cfr_rd("ro/a", 0); say("copy_file_range read-only mount", "t/a");
    assert(!mount(0, "ro", 0, MS_BIND | MS_REMOUNT | MS_NOATIME, 0));
    old(); rd("ro/a", 0, 0); say("noatime mount", "t/a");
    old(); mmap_rd("ro/a", 0); say("mmap noatime mount", "t/a");
    old(); sendfile_rd("ro/a", 0); say("sendfile noatime mount", "t/a");
    old(); splice_rd("ro/a", 0); say("splice noatime mount", "t/a");
    old(); cfr_rd("ro/a", 0); say("copy_file_range noatime mount", "t/a");
    old(); mmap_shared("ro/a", O_RDONLY, PROT_READ, 0); say("mmap MAP_SHARED noatime mount", "t/a");
    assert(!mount(0, "ro", 0, MS_BIND | MS_REMOUNT | MS_STRICTATIME, 0));
    ahead(); rd("ro/a", 0, 0); say("strictatime mount, atime ahead: read", "t/a");
    ahead(); mmap_rd("ro/a", 0); say("strictatime mount, atime ahead: mmap", "t/a");
    ahead(); mmap_shared("ro/a", O_RDONLY, PROT_READ, 0); say("strictatime mount, atime ahead: mmap MAP_SHARED", "t/a");
    ahead(); sendfile_rd("ro/a", 0); say("strictatime mount, atime ahead: sendfile", "t/a");
    ahead(); splice_rd("ro/a", 0); say("strictatime mount, atime ahead: splice", "t/a");
    ahead(); cfr_rd("ro/a", 0); say("strictatime mount, atime ahead: copy_file_range", "t/a");
    ahead(); rd("t/a", 0, 0); say("relatime beside it, atime ahead: read", "t/a");
    assert(!umount("ro") && !umount("t"));
    assert(!rmdir("ro") && !rmdir("t") && !chdir("/") && !rmdir(d));
    return 0;
}
