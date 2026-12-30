// A watch on a directory hears of a file in it that was unlinked while open: the deletion, and then the close, which Linux reports with
// the file's old name (6.18). K5 of the second outside review; `unlinked_close` in abi.rs.
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/inotify.h>
#include <sys/stat.h>
#include <unistd.h>
static void show(int n) {
    char b[4096];
    long r = read(n, b, sizeof b);
    if (r < 0) printf("  nothing\n");
    for (char *p = b; r > 0 && p < b + r;) {
        struct inotify_event *e = (void *)p;
        printf("  %s%s%s%s'%s'\n", e->mask & IN_DELETE ? "DELETE " : "", e->mask & IN_CLOSE_WRITE ? "CLOSE_WRITE " : "",
               e->mask & IN_CLOSE_NOWRITE ? "CLOSE_NOWRITE " : "", e->mask & IN_OPEN ? "OPEN " : "", e->len ? e->name : "");
        p += sizeof *e + e->len;
    }
}
int main(void) {
    setbuf(stdout, 0);
    char dir[] = "/tmp/ucXXXXXX", x[64], y[64];
    if (!mkdtemp(dir)) return 1;
    snprintf(x, sizeof x, "%s/x", dir);
    snprintf(y, sizeof y, "%s/y", dir);
    int n = inotify_init1(IN_NONBLOCK);
    inotify_add_watch(n, dir, IN_CLOSE_WRITE | IN_CLOSE_NOWRITE | IN_DELETE);
    printf("written, unlinked, closed:\n");
    int f = open(x, O_CREAT | O_WRONLY, 0644);
    write(f, "a", 1);
    unlink(x);
    close(f);
    show(n);
    close(open(y, O_CREAT | O_WRONLY, 0644));
    printf("made:\n");
    show(n);
    printf("read, unlinked, closed:\n");
    f = open(y, O_RDONLY);
    unlink(y);
    close(f);
    show(n);
    printf("two descriptors, unlinked, one closed, then the other:\n");
    f = open(x, O_CREAT | O_WRONLY, 0644);
    int g = open(x, O_RDONLY);
    unlink(x);
    close(g);
    show(n);
    close(f);
    show(n);
    rmdir(dir);
    return 0;
}
