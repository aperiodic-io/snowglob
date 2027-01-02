// The cgroup mount at /sys/fs/cgroup, read-only as a container runtime sets it up and as a program that sizes itself finds it.
// Our machine has it so from the start. The host may have it writable: then this program makes it read-only first, in a user
// and mount namespace of its own, so that nothing here can change a limit of the host.
// 1. Where it stands: writing, making folders and files, renaming, changing modes; its flags and its device.
// 2. In a user and mount namespace of its own (one more on the host): the same, a new mount of cgroup2, unmounting it where a
//    more powerful namespace put it, a copy of it and the copy's flags, unmounting a copy while it is in use.
// 3. Back where it stands: remounted read-only again.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <sched.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mount.h>
#include <sys/stat.h>
#include <sys/statfs.h>
#include <sys/statvfs.h>
#include <sys/wait.h>
#include <unistd.h>
#define FLAGS (MS_REMOUNT | MS_BIND | MS_RDONLY | MS_NOSUID | MS_NODEV | MS_NOEXEC)
static void say(const char *what, long r) { printf("%s: %s\n", what, r < 0 ? strerrorname_np(errno) : "0"); }
static void put(const char *path, const char *text) {
    int f = open(path, O_WRONLY);
    if (f < 0 || write(f, text, strlen(text)) < 0) exit(2);
    close(f);
}
// A user namespace in which we are root, and a mount namespace of our own.
static void own(void) {
    uid_t u = getuid();
    gid_t g = getgid();
    char m[32];
    if (unshare(CLONE_NEWUSER | CLONE_NEWNS)) puts("no namespaces of its own"), exit(1);
    snprintf(m, sizeof m, "0 %u 1", u);
    put("/proc/self/uid_map", m);
    put("/proc/self/setgroups", "deny");
    snprintf(m, sizeof m, "0 %u 1", g);
    put("/proc/self/gid_map", m);
    if (mount(0, "/", 0, MS_REC | MS_PRIVATE, 0)) puts("no private mounts"), exit(1);
}
// Whether /sys/fs/cgroup is a read-only mount, as /proc/self/mountinfo says.
static int read_only(void) {
    FILE *f = fopen("/proc/self/mountinfo", "r");
    char l[1024];
    int ro = 0;
    while (f && fgets(l, sizeof l, f)) {
        char point[256], opts[256];
        if (sscanf(l, "%*s %*s %*s %*s %255s %255s", point, opts) == 2 && !strcmp(point, "/sys/fs/cgroup"))
            ro = !strncmp(opts, "ro", 2) && (opts[2] == ',' || !opts[2]);
    }
    if (f) fclose(f);
    return ro;
}
static void where_it_stands(void) {
    struct statfs s;
    say("statfs", statfs("/sys/fs/cgroup", &s));
    printf("cgroup2: %d\n", s.f_type == 0x63677270);
    struct statvfs v;
    say("statvfs", statvfs("/sys/fs/cgroup", &v));
    printf("read-only: %d\n", !!(v.f_flag & ST_RDONLY));
    say("statvfs of a file in it", statvfs("/sys/fs/cgroup/cgroup.controllers", &v));
    printf("read-only: %d\n", !!(v.f_flag & ST_RDONLY));
    struct stat a, b;
    say("stat", stat("/", &a) | stat("/sys/fs/cgroup/cgroup.controllers", &b));
    printf("a device of its own: %d\n", a.st_dev != b.st_dev);
    say("open cgroup.controllers for writing", open("/sys/fs/cgroup/cgroup.controllers", O_WRONLY));
    say("open cgroup.controllers for reading and writing", open("/sys/fs/cgroup/cgroup.controllers", O_RDWR));
    say("open cgroup.controllers for reading", open("/sys/fs/cgroup/cgroup.controllers", O_RDONLY));
    say("create a file", open("/sys/fs/cgroup/x", O_WRONLY | O_CREAT, 0644));
    say("make a group", mkdir("/sys/fs/cgroup/sub", 0755));
    say("rename", rename("/sys/fs/cgroup/cgroup.controllers", "/sys/fs/cgroup/y"));
    say("a link", link("/sys/fs/cgroup/cgroup.controllers", "/sys/fs/cgroup/y"));
    say("a symbolic link", symlink("cgroup.controllers", "/sys/fs/cgroup/y"));
    say("remove", unlink("/sys/fs/cgroup/cgroup.controllers"));
    say("chmod", chmod("/sys/fs/cgroup/cgroup.controllers", 0666));
    say("chown", chown("/sys/fs/cgroup/cgroup.controllers", 0, 0));
    say("truncate", truncate("/sys/fs/cgroup/cgroup.controllers", 0));
    say("utimes", utimensat(AT_FDCWD, "/sys/fs/cgroup/cgroup.controllers", 0, 0));
    // The same from inside it, and through a descriptor of the folder.
    int d = open("/sys/fs/cgroup", O_RDONLY | O_DIRECTORY);
    say("openat for writing", openat(d, "cgroup.controllers", O_WRONLY));
    say("mkdirat", mkdirat(d, "sub", 0755));
    say("into it", chdir("/sys/fs/cgroup"));
    say("open for writing from inside", open("cgroup.controllers", O_WRONLY));
    say("make a group from inside", mkdir("sub", 0755));
    say("rmdir of itself", rmdir("."));
    say("back", chdir("/"));
    close(d);
}
static void in_namespaces_of_its_own(void) {
    own();
    where_it_stands();
    say("remount read-only", mount(0, "/sys/fs/cgroup", 0, FLAGS, 0));
    say("remount without nosuid", mount(0, "/sys/fs/cgroup", 0, FLAGS & ~MS_NOSUID, 0));
    say("remount writable", mount(0, "/sys/fs/cgroup", 0, FLAGS & ~MS_RDONLY, 0));
    say("unmount it", umount("/sys/fs/cgroup"));
    say("unmount it, detached", umount2("/sys/fs/cgroup", MNT_DETACH));
    char d[] = "/tmp/cgXXXXXX";
    if (!mkdtemp(d) || chdir(d)) puts("no folder"), exit(1);
    mkdir("a", 0755), mkdir("b", 0755), mkdir("c", 0755);
    say("mount cgroup2 without a cgroup namespace", mount("none", "a", "cgroup2", 0, 0));
    say("mount cgroup2 read-only without a cgroup namespace", mount("none", "a", "cgroup2", MS_RDONLY, 0));
    say("a copy", mount("/sys/fs/cgroup", "b", 0, MS_BIND, 0));
    struct statvfs v;
    say("statvfs of the copy", statvfs("b", &v));
    printf("the copy read-only: %d\n", !!(v.f_flag & ST_RDONLY));
    say("the copy writable", mount(0, "b", 0, FLAGS & ~MS_RDONLY, 0));
    say("make a group in the copy", mkdir("b/sub", 0755));
    say("open for writing in the copy", open("b/cgroup.controllers", O_WRONLY));
    say("into the copy", chdir("b"));
    say("unmount the copy in use", umount("../b"));
    say("unmount the copy detached", umount2("../b", MNT_DETACH));
    int f = open("cgroup.controllers", O_RDONLY);
    char buf[256];
    say("read through the detached copy", f < 0 ? -1 : read(f, buf, sizeof buf));
    say("open for writing in the detached copy", open("cgroup.controllers", O_WRONLY));
    say("back", chdir(d));
    say("unmount it again", umount("b"));
    say("copy of the tree below /sys, not recursive", mount("/sys", "c", 0, MS_BIND, 0));
    say("copy of the tree below /sys/fs, not recursive", mount("/sys/fs", "c", 0, MS_BIND, 0));
    rmdir("a"), rmdir("b"), rmdir("c"), chdir("/"), rmdir(d);
}
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    if (!read_only()) {
        own();
        if (mount(0, "/sys/fs/cgroup", 0, FLAGS, 0)) return puts("not read-only"), 1;
    }
    puts("1. where it stands");
    where_it_stands();
    puts("2. in namespaces of its own");
    pid_t c = fork();
    if (!c) {
        in_namespaces_of_its_own();
        _exit(0);
    }
    int st;
    waitpid(c, &st, 0);
    printf("exit %d\n", WIFEXITED(st) ? WEXITSTATUS(st) : -1);
    puts("3. where it stands");
    say("remount read-only again", mount(0, "/sys/fs/cgroup", 0, FLAGS, 0));
    where_it_stands();
    return 0;
}
