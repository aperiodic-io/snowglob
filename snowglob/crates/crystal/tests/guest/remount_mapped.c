// A read-only remount of a mount (MS_REMOUNT | MS_BIND | MS_RDONLY) while a mapping still holds a file that was opened there for
// writing: Linux refuses it with EBUSY, whether the mapping is shared or private, writable or not now, in this process or a child,
// split in two or moved; a file opened read-only doesn't count, nor one opened through another mount of the same files.
// `a_read_only_remount_waits_for_mappings_of_files_open_for_writing` in abi.rs.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <sched.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/mount.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>
#define M "/tmp/rm"
#define B "/tmp/rb"
static void say(const char *w, int r) { printf("%s: %s\n", w, r < 0 ? strerrorname_np(errno) : "0"); }
static int ro(const char *d) { return mount(0, d, 0, MS_REMOUNT | MS_BIND | MS_RDONLY, 0); }
static int rw(const char *d) { return mount(0, d, 0, MS_REMOUNT | MS_BIND, 0); }
// Maps the file and closes it: only the mapping holds it then.
static char *mapped(const char *path, int how, int prot, int flags, size_t len) {
    int f = open(path, how);
    char *p = mmap(0, len, prot, flags, f, 0);
    close(f);
    return p == MAP_FAILED ? 0 : p;
}
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    if (unshare(CLONE_NEWNS)) return puts("no mount namespace"), 1;
    if (mount(0, "/", 0, MS_REC | MS_PRIVATE, 0)) return puts("no private mounts"), 1;
    mkdir(M, 0700);
    say("tmpfs", mount("t", M, "tmpfs", 0, 0));
    int f = open(M "/a", O_CREAT | O_RDWR, 0600);
    ftruncate(f, 4 * 4096);
    char *p = mmap(0, 4096, PROT_READ | PROT_WRITE, MAP_SHARED, f, 0);
    say("read-only while the file is open for writing", ro(M));
    close(f);
    say("while a shared writable mapping holds it", ro(M));
    mprotect(p, 4096, PROT_READ);
    say("while that mapping is read-only now", ro(M));
    munmap(p, 4096);
    say("with nothing left", ro(M));
    say("writable again", rw(M));

    p = mapped(M "/a", O_RDONLY, PROT_READ, MAP_SHARED, 4096);
    say("while a file opened read-only is mapped shared", ro(M));
    rw(M);
    munmap(p, 4096);
    p = mapped(M "/a", O_RDWR, PROT_READ | PROT_WRITE, MAP_PRIVATE, 4096);
    say("while a private mapping holds a file opened for writing", ro(M));
    munmap(p, 4096);
    p = mapped(M "/a", O_RDWR, PROT_READ, MAP_SHARED, 4096);
    say("while a read-only shared mapping holds it", ro(M));
    munmap(p, 4096);

    // Split in two, then moved.
    p = mapped(M "/a", O_RDWR, PROT_READ | PROT_WRITE, MAP_SHARED, 3 * 4096);
    munmap(p + 4096, 4096);
    munmap(p, 4096);
    say("while the last of three pages is left", ro(M));
    char *q = mremap(p + 2 * 4096, 4096, 2 * 4096, MREMAP_MAYMOVE);
    say("while it is moved and grown", q == MAP_FAILED ? -1 : ro(M));
    munmap(q, 2 * 4096);
    say("with it gone", ro(M));
    rw(M);

    // In a child only.
    p = mapped(M "/a", O_RDWR, PROT_READ | PROT_WRITE, MAP_SHARED, 4096);
    int pp[2];
    pipe(pp);
    pid_t c = fork();
    if (!c) {
        char b;
        close(pp[1]);
        read(pp[0], &b, 1);
        _exit(0);
    }
    munmap(p, 4096);
    say("while a child holds the mapping", ro(M));
    close(pp[1]);
    waitpid(c, 0, 0);
    say("after the child ended", ro(M));
    rw(M);

    // Another mount of the same files: each mount counts its own.
    mkdir(B, 0700);
    say("a bind mount", mount(M, B, 0, MS_BIND, 0));
    p = mapped(B "/a", O_RDWR, PROT_READ | PROT_WRITE, MAP_SHARED, 4096);
    say("the mount it was not opened through", ro(M));
    say("the mount it was opened through", ro(B));
    rw(M);
    // Unmounted lazily, the mount lives on in the mapping; a new mount doesn't get its place.
    say("unmounting the bind mount lazily", umount2(B, MNT_DETACH));
    say("another bind mount there", mount(M, B, 0, MS_BIND, 0));
    say("that one read-only", ro(B));
    rw(B);
    p[0] = 1;
    munmap(p, 4096);
    umount(B);
    umount(M);
    return 0;
}
