// once ROUNDS: calls that must happen exactly once. Done twice or left out, each of them shows: numbers appended to a file and read again
// with the position the kernel keeps, numbers through a pipe one byte at a time, a counter in an eventfd, a position moved by steps,
// memory that is mapped, written, taken away and must be new the next time. Prints how many were wrong.
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/eventfd.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <unistd.h>
int main(int c, char **a) {
  int n = atoi(a[1]), p[2], bad = 0, wrong[6] = {0}; char name[64];
  snprintf(name, sizeof name, "/tmp/once%d", getpid());
  int f = open(name, O_CREAT | O_TRUNC | O_WRONLY | O_APPEND, 0600), r = open(name, O_RDONLY), s = open(name, O_RDONLY), e = eventfd(0, 0);
  if (pipe(p) || f < 0 || r < 0 || e < 0) return 1;
  puts("begun"); fflush(stdout);
  if (!fork()) {
    close(p[0]);
    for (int i = 0; i < n; i++) { unsigned char b = i * 7; if (write(p[1], &b, 1) != 1) _exit(1); }
    _exit(0);
  }
  close(p[1]);
  for (int i = 0; i < n; i++) {
    int v = -1; unsigned char b; uint64_t one = 1;
    wrong[0] += write(f, &i, 4) != 4;
    wrong[1] += read(r, &v, 4) != 4 || v != i;
    wrong[2] += read(p[0], &b, 1) != 1 || b != (unsigned char)(i * 7);
    wrong[3] += write(e, &one, 8) != 8;
    wrong[4] += lseek(s, 3, SEEK_CUR) != 3l * (i + 1);
    if (i % 4 == 0) {
      // 80 KB: more than the pool in the process takes, so both calls reach the kernel and its helper.
      char *m = mmap(0, 81920, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
      for (int k = 0; k < 81920; k += 4096) { wrong[5] += m[k] != 0; m[k] = 1; }
      wrong[5] += munmap(m, 81920) != 0;
    }
  }
  unsigned char b; uint64_t all = 0; int st = 1;
  wrong[2] += read(p[0], &b, 1) != 0;
  wrong[3] += read(e, &all, 8) != 8 || all != n;
  wrong[0] += lseek(f, 0, SEEK_END) != 4l * n;
  wait(&st); wrong[2] += st != 0; unlink(name);
  for (int i = 0; i < 6; i++) bad += wrong[i];
  printf("once: %d wrong (append %d, read %d, pipe %d, eventfd %d, lseek %d, memory %d)\n", bad, wrong[0], wrong[1], wrong[2], wrong[3], wrong[4], wrong[5]);
  return bad != 0;
}
