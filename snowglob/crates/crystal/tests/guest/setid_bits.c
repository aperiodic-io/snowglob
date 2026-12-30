// What becomes of the set-id bits of a file after calls that fail, or change nothing, or write, by its owner who may not keep them, as
// Linux 6.18 does it. Root first gives the file away and becomes its owner; anybody else is its owner already. The second part covers
// the owner who is not root and has no CAP_FSETID: modes 6755, 2755 (group-execute set) and 2745 (group-execute clear), the writer in
// the file's group and not in it. K9 of the second outside review; `set_id_bits_after_calls` in abi.rs.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>
static char f[64];
static char dir[64];
static char ng_files[8][64];
static const char *ops[] = {"write of 1 byte", "pwrite of 1 byte", "truncate to 5", "ftruncate to 5",
                            "fallocate", "write of 0 bytes", "write from a bad address", "chown to same owner"};
static void fresh_mode(const char *path, mode_t mode) {
    unlink(path);
    close(open(path, O_CREAT | O_WRONLY, 0755));
    chmod(path, mode);
}
static void fresh(void) {
    fresh_mode(f, 06755);
}
static void show_at(const char *path, const char *what, long r) {
    int e = errno;
    struct stat st;
    stat(path, &st);
    printf("%s: %ld %s, mode %o\n", what, r, r < 0 ? strerrorname_np(e) : "", st.st_mode & 07777);
}
static void show(const char *what, long r) {
    show_at(f, what, r);
}
static void do_op(const char *path, const char *prefix, int op) {
    int fd;
    long r;
    char what[128];
    snprintf(what, sizeof what, "%s %s", prefix, ops[op]);
    switch (op) {
    case 0: fd = open(path, O_WRONLY); errno = 0; r = write(fd, "x", 1); close(fd); break;
    case 1: fd = open(path, O_WRONLY); errno = 0; r = pwrite(fd, "x", 1, 0); close(fd); break;
    case 2: errno = 0; r = truncate(path, 5); break;
    case 3: fd = open(path, O_WRONLY); errno = 0; r = ftruncate(fd, 5); close(fd); break;
    case 4: fd = open(path, O_WRONLY); errno = 0; r = fallocate(fd, 0, 0, 10); close(fd); break;
    case 5: fd = open(path, O_WRONLY); errno = 0; r = write(fd, "x", 0); close(fd); break;
    case 6: fd = open(path, O_WRONLY); errno = 0; r = write(fd, (void *)8, 4); close(fd); break;
    case 7: errno = 0; r = chown(path, getuid(), getgid()); break;
    default: r = -1; break;
    }
    show_at(path, what, r);
}
static void run_in_group(const char *prefix, mode_t mode) {
    for (int i = 0; i < 8; i++) {
        fresh_mode(f, mode);
        do_op(f, prefix, i);
    }
}
static int ng_ok = 0;
static void precreate_not_in_group(void) {
    ng_ok = 1;
    for (int i = 0; i < 8; i++) {
        snprintf(ng_files[i], sizeof ng_files[i], "%s/ng%d", dir, i);
        close(open(ng_files[i], O_CREAT | O_WRONLY, 0755));
        if (chown(ng_files[i], 4242, 4243) != 0) { ng_ok = 0; return; }
        chmod(ng_files[i], 02745);
    }
}
static void run_not_in_group(void) {
    for (int i = 0; i < 8; i++)
        do_op(ng_files[i], "owner 2745 not-in-group", i);
}
static void print_not_in_group_not_run(int as_root) {
    fprintf(stderr, "NOT RUN: owner 2745 not-in-group: %s\n",
            as_root ? "root could not give the file a group the writer is not in (chown failed)"
                    : "needs root to set up a file owned by the writer with a group the writer is not in");
    for (int i = 0; i < 8; i++)
        printf("owner 2745 not-in-group %s: NOT RUN\n", ops[i]);
}
int main(void) {
    setbuf(stdout, 0);
    char d[] = "/tmp/sbXXXXXX";
    if (!mkdtemp(d)) return 1;
    strcpy(dir, d);
    snprintf(f, sizeof f, "%s/f", dir);
    int started_as_root = (geteuid() == 0);
    if (started_as_root) precreate_not_in_group();
    if (started_as_root && (chown(dir, 4242, 4242) || setgid(4242) || setuid(4242))) return 1;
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
    run_in_group("owner 6755 in-group", 06755);
    run_in_group("owner 2755 in-group", 02755);
    run_in_group("owner 2745 in-group", 02745);
    if (started_as_root && ng_ok) {
        run_not_in_group();
    } else {
        print_not_in_group_not_run(started_as_root);
    }
    for (int i = 0; i < 8; i++)
        unlink(ng_files[i]);
    unlink(f);
    rmdir(dir);
    return 0;
}
