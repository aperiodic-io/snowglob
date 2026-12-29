// Is anyone kept waiting by a pile of mounts? Longest single call, in ms, and what the limit says.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <sched.h>
#include <stdio.h>
#include <string.h>
#include <sys/mount.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
static double ms(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec * 1e3 + t.tv_nsec / 1e6; }
#define L(what, x) do { double t = ms(); long r = x; t = ms() - t; printf("%-34s %8.2f ms  %ld\n", what, t, r); fflush(stdout); } while (0)
int main() {
  unshare(CLONE_NEWNS); mount(0, "/", 0, MS_REC | MS_PRIVATE, 0); int n = 0; double worst = 0, t0 = ms();
  for (;; n++) { double t = ms(); if (n >= 5000 || mount("t", "/mnt", "tmpfs", 0, 0)) break; t = ms() - t; if (t > worst) worst = t; }
  printf("%d mounts on one place, then errno %d; %.0f ms together, longest %.2f ms\n", n, errno, ms() - t0, worst);
  static char p[4096] = "/"; for (int i = 0; i < 580; i++) strcat(p, "mnt/../"); struct stat s;
  L("path 580 times over the pile", stat(p, &s)); L("copy of the namespace", ({ int k = fork(); if (!k) _exit(unshare(CLONE_NEWUSER | CLONE_NEWNS) ? errno : 0); int st; waitpid(k, &st, 0); st >> 8; }));
  int k = 0; for (; k < 20; k++) if (!fork()) { int r = unshare(CLONE_NEWUSER | CLONE_NEWNS) ? errno : 0; if (!r) usleep(300000); _exit(r); } int st, no = 0; while (wait(&st) > 0) no += st != 0; printf("copies refused: %d of %d\n", no, k);
  L("path 580 times, again", stat(p, &s)); L("unlink", ({ close(creat("/tmp/x", 0600)); unlink("/tmp/x"); })); L("take all off", ({ int m = 0; while (!umount2("/mnt", MNT_DETACH)) m++; m; }));
}
