// mkdir, rmdir, chdir, getcwd, readdir, seekdir, unlinked working directory
#include "t.h"
#include <dirent.h>
static int cmp(const void *a, const void *b) { return strcmp(*(char **)a, *(char **)b); }
static void ls(const char *p) {
    char *n[600]; int k = 0;
    DIR *d = opendir(p);
    if (!d) { out("opendir %s: %s\n", p, ename(errno)); return; }
    for (struct dirent *e; (e = readdir(d)) && k < 600;) {
        char t = e->d_type == DT_DIR ? '/' : e->d_type == DT_LNK ? '@' : e->d_type == DT_FIFO ? '|' : ' ';
        n[k] = malloc(300);
        snprintf(n[k++], 300, "%s%c", e->d_name, t);
    }
    closedir(d);
    qsort(n, k, sizeof *n, cmp);
    out("%s: %d entries:", p, k);
    for (int i = 0; i < k && i < 12; i++) out(" %s", n[i]);
    out("\n");
}
int main(void) {
    char b[PATH_MAX];
    R(mkdir("d", 0755));
    R(mkdir("d", 0755));
    R(mkdir("x/y", 0755));
    R(mkdir("d/e/", 0755));
    put("d/file", "1");
    R(symlink("file", "d/link"));
    R(mkfifo("d/fifo", 0600));
    ls("d");
    R(rmdir("d"));
    R(rmdir("d/file"));
    R(rmdir("nope"));
    R(rmdir("d/e/."));
    R(rmdir("d/e/.."));
    R(unlink("d/e"));
    R(chdir("d/e"));
    out("%s\n", getcwd(b, sizeof b));
    R(chdir(".."));
    out("%s\n", getcwd(b, sizeof b));
    R(chdir("file"));
    R(chdir("/../.."));
    out("%s\n", getcwd(b, sizeof b));
    R(chdir("/tmp/t"));
    R(syscall(SYS_getcwd, b, 3));
    int fd = MUST(open("d", O_RDONLY));
    R(fchdir(fd));
    out("%s\n", getcwd(b, sizeof b));
    R(read(fd, b, 10));
    R(chdir(".."));
    // many entries, removed while reading: every one must still be seen exactly once
    R(mkdir("many", 0755));
    for (int i = 0; i < 500; i++) { snprintf(b, sizeof b, "many/%03d", i); close(MUST(open(b, O_CREAT | O_WRONLY, 0600))); }
    ls("many");
    int seen = 0;
    DIR *d = opendir("many");
    for (struct dirent *e; (e = readdir(d));) {
        if (e->d_name[0] == '.') continue;
        snprintf(b, sizeof b, "many/%s", e->d_name);
        seen += unlink(b) == 0;
    }
    rewinddir(d);
    int left = 0;
    while (readdir(d)) left++;
    closedir(d);
    out("removed %d, left %d\n", seen, left);
    R(rmdir("many"));
    // a removed working directory
    R(mkdir("gone", 0755));
    R(chdir("gone"));
    R(rmdir("../gone"));
    R(syscall(SYS_getcwd, b, sizeof b));
    R(open("new", O_CREAT | O_WRONLY, 0600));
    R(chdir("/tmp/t"));
    ls(".");
    return 0;
}
