// statx_mnt: statx gives the mount id and says so in its mask, as Linux does. A program that watches
// mounts (a backup tool, `find -xdev`) needs the id to tell one mount from another. Compared with this
// host's Linux by `statx_gives_the_mount_id` (abi.rs).
#include "t.h"
#ifndef STATX_MNT_ID
#define STATX_MNT_ID 0x1000u
#endif
struct my_statx {
    uint32_t stx_mask;
    uint32_t stx_blksize;
    uint64_t stx_attributes;
    uint32_t stx_nlink;
    uint32_t stx_uid;
    uint32_t stx_gid;
    uint16_t stx_mode;
    uint16_t __spare0;
    uint64_t stx_ino;
    uint64_t stx_size;
    uint64_t stx_blocks;
    uint64_t stx_attributes_mask;
    struct { int64_t tv_sec; uint32_t tv_nsec; int32_t __pad; } stx_atime, stx_btime, stx_ctime, stx_mtime;
    uint32_t stx_rdev_major, stx_rdev_minor, stx_dev_major, stx_dev_minor;
    uint64_t stx_mnt_id;
    uint32_t stx_dio_mem_align, stx_dio_offset_align;
    uint64_t __spare3[12];
};
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    char d[] = "/tmp/tXXXXXX";
    assert(mkdtemp(d)); assert(!chdir(d));
    int f = open("a", O_RDWR | O_CREAT | O_EXCL, 0640);
    assert(f >= 0);
    assert(write(f, "x", 1) == 1);
    struct my_statx sx;
    memset(&sx, 0, sizeof sx);
    P(syscall(SYS_statx, f, "", AT_EMPTY_PATH, STATX_ALL, &sx));
    printf("has mnt id %d\n", !!(sx.stx_mask & STATX_MNT_ID));
    printf("mnt id nonzero %d\n", sx.stx_mnt_id != 0);
    // A second file on the same mount must give the same id.
    struct my_statx sy;
    memset(&sy, 0, sizeof sy);
    P(syscall(SYS_statx, AT_FDCWD, "a", 0, STATX_ALL, &sy));
    printf("same mount %d\n", sx.stx_mnt_id == sy.stx_mnt_id);
    // /proc is another mount: a different id.
    struct my_statx sz;
    memset(&sz, 0, sizeof sz);
    P(syscall(SYS_statx, AT_FDCWD, "/proc/self", 0, STATX_ALL, &sz));
    printf("proc has mnt id %d\n", !!(sz.stx_mask & STATX_MNT_ID));
    printf("different mount %d\n", sx.stx_mnt_id != sz.stx_mnt_id);
    P(close(f));
    P(unlink("a"));
    P(chdir("/"));
    P(rmdir(d));
    return 0;
}
