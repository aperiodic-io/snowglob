// What inotify tells for a list of small changes, one line each: test.sh compares the output with Linux.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/inotify.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>
static const char *nm[] = {"ACCESS", "MODIFY", "ATTRIB", "CLOSE_WRITE", "CLOSE_NOWRITE", "OPEN", "MOVED_FROM", "MOVED_TO", "CREATE", "DELETE", "DELETE_SELF", "MOVE_SELF", "?", "UNMOUNT", "OVERFLOW", "IGNORED"};
static int f;
static void told(const char *what) {
  char b[65536] __attribute__((aligned(8))); int n; printf("%-34s", what); unsigned last = 0;
  while ((n = read(f, b, sizeof b)) > 0) for (int i = 0; i < n;) {
    struct inotify_event *e = (void *)(b + i); printf(" %d:", e->wd); for (int k = 0; k < 16; k++) if (e->mask >> k & 1) printf("%s", nm[k]);
    printf("%s%s%s%s", e->mask & IN_ISDIR ? "/" : "", e->len ? "=" : "", e->len ? e->name : "", e->cookie ? e->cookie == last ? "(same)" : "(new)" : ""); if (e->cookie) last = e->cookie; i += sizeof *e + e->len;
  }
  puts("");
}
#define DO(x) do { x; told(#x); } while (0)
static void put(const char *n, int fl) { int d = open(n, O_CREAT | O_RDWR | fl, 0600); if (write(d, "x", 1)) {} close(d); }
static int watch(const char *n, unsigned m) { return inotify_add_watch(f, n, m); }
int main(int c, char **v) {
  if (chdir(v[1]) || mkdir("d", 0700) || mkdir("e", 0700)) return 2;
  f = inotify_init1(IN_NONBLOCK); watch("d", IN_ALL_EVENTS); watch("e", IN_ALL_EVENTS); int q; char b[256];
  DO(put("d/a", 0)); DO(put("d/a", O_TRUNC)); DO(close(open("d/a", O_WRONLY | O_TRUNC))); DO(close(open("d/a", O_WRONLY | O_TRUNC))); DO(close(open("d/new", O_WRONLY | O_CREAT | O_TRUNC, 0600)));
  DO(put("d/a", O_APPEND)); DO(truncate("d/a", 10)); DO(truncate("d/a", 10)); DO(chmod("d/a", 0644)); DO(chown("d/a", 0, 0)); DO(utimensat(AT_FDCWD, "d/a", 0, 0));
  watch("d/a", IN_ALL_EVENTS); watch("d/new", IN_ALL_EVENTS);
  DO(unlink("d/new")); DO(link("d/a", "e/b")); DO(put("e/b", 0)); DO(unlink("e/b")); DO(put("d/a", 0)); DO(chmod("d/a", 0600));
  DO(link("d/a", "d/c")); DO(unlink("d/c")); DO(rename("d/a", "e/a")); DO(rename("e/a", "e/a")); put("d/a", 0); told("another"); DO(rename("d/a", "e/a")); DO(rename("d/none", "e/a"));
  put("d/x", 0); put("e/y", 0); told("two"); watch("d/x", IN_ALL_EVENTS); watch("e/y", IN_ALL_EVENTS); DO(renameat2(AT_FDCWD, "d/x", AT_FDCWD, "e/y", RENAME_EXCHANGE)); DO(renameat2(AT_FDCWD, "d/x", AT_FDCWD, "d/z", RENAME_NOREPLACE));
  DO(mkdir("d/s", 0700)); watch("d/s", IN_ALL_EVENTS); DO(rename("d/s", "e/s")); DO(chmod("e/s", 0755)); DO(rmdir("e/s")); DO(symlink("z", "d/l")); DO(close(open("d/l", O_RDONLY))); DO(watch("d/l", IN_ALL_EVENTS | IN_DONT_FOLLOW)); DO(unlink("d/l")); DO(mkfifo("d/f", 0600)); DO(unlink("d/f"));
  q = open("d/z", O_RDWR); told("open"); DO(if (pread(q, b, 9, 0)) {}); DO(if (pread(q, b, 9, 99)) {}); DO(if (pwrite(q, b, 0, 0)) {}); DO(ftruncate(q, 5000)); DO(fallocate(q, 0, 0, 9000)); char *m = mmap(0, 4096, 3, MAP_SHARED, q, 0); DO(m[0] = 1); DO(munmap(m, 4096));
  // A deleted file that is still open tells its old directory on Linux, not on the base: here nobody watches that.
  mkdir("u", 0700); DO(rename("d/z", "u/z")); DO(unlink("u/z")); DO(fchmod(q, 0600)); DO(if (write(q, "x", 1)) {}); DO(close(q));
  put("d/o", 0); told("one"); DO(watch("d/o", IN_OPEN | IN_ONESHOT)); DO(put("d/o", 0)); DO(watch("d/o", IN_MODIFY)); DO(watch("d/o", IN_OPEN | IN_MASK_ADD)); DO(put("d/o", 0)); DO(watch("d/o", IN_OPEN | IN_MASK_CREATE)); printf("%d\n", errno);
  DO(watch("d", IN_CREATE)); DO(put("d/only", 0)); DO(inotify_rm_watch(f, 2)); DO(put("e/n", 0));
  sprintf(b, "/proc/self/fd/%d", f); char l[64] = ""; if (readlink(b, l, 63)) {} puts(l);
  sprintf(b, "/proc/self/fdinfo/%d", f); FILE *i = fopen(b, "r"); while (fgets(b, sizeof b, i)) if (!strncmp(b, "inotify", 7)) { char *t = strstr(b, " ino:"), *u = strstr(b, " mask:"); *t = 0; printf("%s%.*s\n", b, (int)strcspn(u + 1, " ") + 1, u); }
  for (char **p = (char *[]){"max_queued_events", "max_user_instances", "max_user_watches", 0}; *p; p++) { sprintf(b, "/proc/sys/fs/inotify/%s", *p); i = fopen(b, "r"); int n = 0; if (i && fscanf(i, "%d", &n)) {} printf("%s %s\n", *p, n > 0 ? "a number" : "none"); }
}
