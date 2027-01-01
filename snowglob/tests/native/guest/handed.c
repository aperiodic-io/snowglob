// handed: for `pk handed`. A process maps 16 pages of a file, shared and writable, and sleeps; another one does what it is told on its
// input, a line each: "w V" writes V into every page of the file, "p" punches them, so that their frames are given back, and "s V X" wakes
// the sleeper, which must find V in every page and then, if X isn't 0, writes X there through its mapping. Each line is answered by the
// number of pages that were wrong.
#define _GNU_SOURCE
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/mman.h>
#include <unistd.h>
#define N 16
int main(void) {
  int f = open("/tmp/handed", O_RDWR | O_CREAT | O_TRUNC, 0600), go[2], ack[2];
  unsigned a[2], bad;
  char l[64], c;
  if (f < 0 || ftruncate(f, N * 4096) || pipe(go) || pipe(ack)) return 2;
  volatile unsigned *m = mmap(0, N * 4096, 3, MAP_SHARED, f, 0);
  if (m == MAP_FAILED) return 2;
  if (!fork()) {
    close(go[1]);
    while (read(go[0], a, 8) == 8) {
      bad = 0;
      for (int i = 0; i < N; i++) bad += m[i * 1024] != a[0];
      for (int i = 0; i < N && a[1]; i++) m[i * 1024] = a[1];
      if (write(ack[1], &bad, 4) != 4) return 2;
    }
    return 0;
  }
  while (fgets(l, sizeof l, stdin)) {
    bad = a[0] = a[1] = 0;
    sscanf(l, "%c %u %u", &c, &a[0], &a[1]);
    for (int i = 0; i < N; i++) {
      if (c == 'w' && pwrite(f, a, 4, i * 4096) != 4) return 2;
      if (c == 'p' && fallocate(f, FALLOC_FL_PUNCH_HOLE | FALLOC_FL_KEEP_SIZE, i * 4096, 4096)) return 2;
    }
    if (c == 's' && (write(go[1], a, 8) != 8 || read(ack[0], &bad, 4) != 4)) return 2;
    dprintf(1, "%u\n", bad);
  }
  return 0;
}
