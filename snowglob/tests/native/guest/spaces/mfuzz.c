// Random mounts, renames and pivots in a namespace of its own, the same on Linux and in the sandbox. mfuzz FIRST COUNT [OPS] [v]
#define _GNU_SOURCE
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <sched.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mount.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>
static unsigned long R, H; static int loud, U, G, N;
static unsigned rnd(unsigned n) { R ^= R << 13; R ^= R >> 7; R ^= R << 17; return (R >> 11) % n; }
static void mix(const char *s) { for (; *s; s++) H = (H ^ (unsigned char)*s) * 1099511628211ul; }
static const char *names[] = {"a", "b", "c", "f"};
static char *path(char *b) { static const char *tops[] = {"/w", "/w", "/w", "", ".", "..", "/w/../w"}; strcpy(b, tops[rnd(7)]); int n = rnd(4); if (!*b && !n) strcpy(b, "/"); while (n--) { strcat(b, "/"); strcat(b, rnd(12) ? names[rnd(4)] : ".."); } if (!*b) strcpy(b, "/"); return b; }
static void put(const char *f, const char *s) { int d = open(f, O_WRONLY); if (d >= 0) { if (write(d, s, strlen(s)) < 0) {} close(d); } }
static void user(int fl) { char b[40]; int u = geteuid(), g = getegid(); if (unshare(CLONE_NEWUSER | fl)) return; put("/proc/self/setgroups", "deny"); sprintf(b, "0 %d 1", u); put("/proc/self/uid_map", b); sprintf(b, "0 %d 1", g); put("/proc/self/gid_map", b); }
static int cmp(const void *a, const void *b) { return strcmp(*(char **)a, *(char **)b); }
static void tree(int d, const char *at, int deep) {
  char *v[64]; int n = 0; DIR *q = fdopendir(dup(d)); if (!q) return; rewinddir(q); for (struct dirent *e; (e = readdir(q)) && n < 64;) if (e->d_name[0] != '.' && strcmp(e->d_name, "proc")) v[n++] = strdup(e->d_name); closedir(q); qsort(v, n, sizeof *v, cmp);
  for (int i = 0; i < n; i++) { char p[700]; struct stat s; snprintf(p, 700, "%s/%s", at, v[i]); int r = fstatat(d, v[i], &s, AT_SYMLINK_NOFOLLOW); char l[800]; int w = faccessat(d, v[i], W_OK, 0) ? errno : 0; snprintf(l, 800, "%s %c%d%s", p, r ? '!' : S_ISDIR(s.st_mode) ? 'd' : 'f', w, " "); mix(l); if (loud > 1) printf("%s", l); if (!r && S_ISDIR(s.st_mode) && deep) { int k = openat(d, v[i], O_RDONLY | O_DIRECTORY); if (k >= 0) { tree(k, p, deep - 1); close(k); } } free(v[i]); }
}
static void look(void) {
  char b[4096]; int d = open("/", O_RDONLY | O_DIRECTORY); if (d >= 0) { tree(d, "", 4); close(d); } if (loud > 1) printf("\n");
  long r = syscall(SYS_getcwd, b, 4096); if (r < 0) sprintf(b, "E%d", errno); mix(b); if (loud > 1) printf("     cwd %s\n", b);
  // Mount points and flags, without numbers, as a set.
  FILE *f = fopen("/proc/self/mountinfo", "r"); if (!f) f = fopen("/w/proc/self/mountinfo", "r"); char *v[200]; int n = 0; if (f) { while (fgets(b, 4096, f) && n < 200) { char x[4][1100]; if (sscanf(b, "%*d %*d %*s %1000s %1000s %1000s", x[0], x[1], x[2]) == 3 && !strstr(x[1], "proc") && strncmp(x[1], "/sys", 4) && strncmp(x[1], "/dev", 4)) { char l[3400], *del = strstr(x[0], "//deleted"); if (del) x[0][0] = '?', x[0][1] = 0; snprintf(l, 3400, "%s@%s %s;", x[0], x[1], x[2]); v[n++] = strdup(l); } } fclose(f); }
  qsort(v, n, sizeof *v, cmp); for (int i = 0; i < n; i++) { mix(v[i]); if (loud > 1) printf("     %s\n", v[i]); }
}
static void one(unsigned long seed, int ops) {
  char a[99], b[99]; int fds[4] = {-1, -1, -1, -1}; R = seed * 0x9e3779b97f4a7c15ul + 1; for (int i = 0; i < 9; i++) rnd(2); H = 14695981039346656037ul;
  user(CLONE_NEWNS); mount(0, "/", 0, MS_REC | MS_PRIVATE, 0); mount("t", "/tmp/mf", "tmpfs", 0, "mode=755"); mkdir("/tmp/mf/old", 0755); mkdir("/tmp/mf/w", 0755); mkdir("/tmp/mf/proc", 0755); if (mount("/proc", "/tmp/mf/proc", 0, MS_BIND | MS_REC, 0)) mix("noproc");
  if (syscall(SYS_pivot_root, "/tmp/mf", "/tmp/mf/old")) { printf("no pivot %d\n", errno); return; } chdir("/"); umount2("/old", MNT_DETACH); rmdir("/old"); mount("w", "/w", "tmpfs", 0, "mode=755");
  chdir("/w"); mkdir("a", 0755); mkdir("b", 0755); mkdir("a/b", 0755); mkdir("a/c", 0755); mkdir("b/c", 0755); close(creat("f", 0644)); close(creat("a/f", 0644)); int users = 0, away = 0;
  for (int i = 0; i < ops; i++) {
    long r = 0; const char *what; errno = 0; int k = rnd(4); path(a); path(b); unsigned fl = 0;
    switch (rnd(24)) {
    case 0: case 1: what = "mkdir"; r = mkdir(a, 0755); break;
    case 2: what = "rmdir"; r = rmdir(a); break;
    case 3: what = "creat"; r = creat(a, 0644); if (r >= 0) { close(r); r = 0; } break;
    case 4: what = "unlink"; r = unlink(a); break;
    case 5: case 6: what = "rename"; r = rename(a, b); break;
    case 7: case 8: case 9: what = "bind"; r = mount(a, b, 0, MS_BIND, 0); break;
    case 10: case 11: what = "rbind"; r = mount(a, b, 0, MS_BIND | MS_REC, 0); break;
    case 12: case 13: what = "tmpfs"; fl = rnd(2) ? MS_NOSUID : 0; r = mount("n", a, "tmpfs", fl, "mode=755"); break;
    case 14: what = "umount"; struct stat x, y; if (away || (!stat(a, &x) && !stat("/", &y) && x.st_ino == y.st_ino && x.st_dev == y.st_dev)) break; /* Linux makes the file system of the own root read-only */ r = umount(a); break;
    case 15: case 16: what = "detach"; r = umount2(a, MNT_DETACH); break;
    case 17: what = "remount"; fl = rnd(2) ? MS_RDONLY : 0; r = mount(0, a, 0, MS_REMOUNT | MS_BIND | fl | (rnd(3) ? 0 : MS_NOEXEC), 0); break;
    case 18: what = "chdir"; r = chdir(a); break;
    case 19: what = "open"; if (fds[k] >= 0) close(fds[k]); r = fds[k] = open(a, O_RDONLY); if (r >= 0) r = 0; break;
    case 20: if (rnd(2)) { what = "fchdir"; r = fchdir(fds[k]); } else { what = "close"; r = close(fds[k]); fds[k] = -1; } break;
    case 21: what = "pivot"; r = syscall(SYS_pivot_root, a, b); break;
    case 22: if (rnd(3)) { what = "link"; r = link(a, b); } else { what = "chroot"; r = chroot(a); away = 1; } break;
    default: if (rnd(4) || users > 2) { what = "openat .."; r = openat(fds[k], "../f", O_RDONLY); if (r >= 0) { close(r); r = 0; } } else { what = "new namespaces"; users++; if (rnd(2)) user(CLONE_NEWNS); else r = unshare(CLONE_NEWNS); }
    }
    char l[400]; snprintf(l, 400, "%2d %s %s %s fl=%x fd=%d -> %ld %s", i, what, a, b, fl, k, r, r < 0 ? strerrorname_np(errno) : ""); mix(l); if (loud) printf("%s\n", l); look(); if (loud) printf("     %016lx\n", H);
  }
  printf("%lu %016lx\n", seed, H); fflush(stdout);
}
int main(int n, char **v) {
  unsigned long from = atol(v[1]), cnt = atol(v[2]); int ops = n > 3 ? atoi(v[3]) : 40; loud = n > 4 ? atoi(v[4]) : 0; mkdir("/tmp/mf", 0755); setvbuf(stdout, malloc(1 << 20), _IOFBF, 1 << 20);
  for (unsigned long s = from; s < from + cnt; s++) { fflush(stdout); int p = fork(), st; if (!p) { alarm(20); one(s, ops); fflush(stdout); _exit(0); } waitpid(p, &st, 0); if (st) printf("%lu ended %x\n", s, st); }
}
