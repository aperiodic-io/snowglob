// Several programs, each in namespaces of its own, that keep checking that nothing of the others shows. nsmt PROGRAMS ROUNDS
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <sched.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ipc.h>
#include <sys/mman.h>
#include <sys/mount.h>
#include <sys/shm.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <unistd.h>
static void put(const char *f, const char *s) { int d = open(f, O_WRONLY); if (d >= 0) { write(d, s, strlen(s)); close(d); } }
#define T(c) do { if (!(c)) { bad++; dprintf(2, "WRONG program %d round %d line %d: %s errno %d\n", me, r, __LINE__, #c, errno); } } while (0)
static int inside(int me, int rounds) {
  int bad = 0, r = 0; char b[200], h[70], want[70]; sprintf(want, "host%d", me); sethostname(want, strlen(want));
  T(mount(0, "/", 0, MS_REC | MS_PRIVATE, 0) == 0); T(mount("own", "/tmp", "tmpfs", 0, 0) == 0); T(mount("proc", "/proc", "proc", 0, 0) == 0);
  int id = shmget(77, 4096, IPC_CREAT | 0600); int *m = shmat(id, 0, 0); T(m != (void *)-1); *m = me;
  int s = socket(AF_UNIX, SOCK_STREAM, 0); struct sockaddr_un a = {AF_UNIX, "\0same name"}; T(bind(s, (void *)&a, 12) == 0);
  for (r = 0; r < rounds; r++) {
    T(getpid() == 1); T(geteuid() == 0); T(!gethostname(h, 70) && !strcmp(h, want)); T(*m == me);
    sprintf(b, "/tmp/f%d", r % 20); int f = open(b, O_CREAT | O_RDWR | O_TRUNC, 0600); T(f >= 0); write(f, want, strlen(want)); close(f);
    sprintf(b, "/tmp/d%d", r % 7); mkdir(b, 0755); T(mount("/tmp", b, 0, MS_BIND, 0) == 0); strcat(b, "/f0"); struct stat x; T(stat(b, &x) == 0); *strrchr(b, '/') = 0; T(umount(b) == 0);
    T(kill(300, 0) == -1 && errno == ESRCH);
    int p = fork(); if (!p) { if (r % 5 == 0) { if (unshare(CLONE_NEWUSER | CLONE_NEWNS | CLONE_NEWPID)) _exit(3); int q = fork(); if (!q) _exit(getpid() == 1 ? 7 : 4); int st; waitpid(q, &st, 0); _exit(WEXITSTATUS(st)); } _exit(getppid() == 1 && getpid() < 5000000 ? 7 : 5); }
    int st = 0; T(waitpid(p, &st, 0) == p); T(WIFEXITED(st) && WEXITSTATUS(st) == 7);
    f = shmget(77, 0, 0); T(f == id);
  }
  return bad != 0;
}
int main(int c, char **v) {
  int n = atoi(v[1]), rounds = atoi(v[2]), bad = 0, me = 0, r = 0; char b[60]; int u = getuid(), g = getgid();
  for (me = 0; me < n; me++) if (!fork()) {
    if (unshare(CLONE_NEWUSER | CLONE_NEWNS | CLONE_NEWPID | CLONE_NEWNET | CLONE_NEWUTS | CLONE_NEWIPC)) { dprintf(2, "WRONG unshare %d\n", errno); _exit(1); }
    put("/proc/self/setgroups", "deny"); sprintf(b, "0 %d 1", u); put("/proc/self/uid_map", b); sprintf(b, "0 %d 1", g); put("/proc/self/gid_map", b);
    int p = fork(), st; if (!p) _exit(inside(me, rounds)); waitpid(p, &st, 0); _exit(st != 0);
  }
  for (int st; wait(&st) > 0;) bad += st != 0;
  printf("%s namespaces: %d programs, %d rounds, %d bad\n", bad ? "WRONG" : "ok", n, rounds, bad); return bad != 0;
}
