// punch ROUNDS [other|file]: one process maps 64 pages of a file and sleeps; another punches one page of it at a time and writes it again,
// so the page has a new frame and the old one is given back, then wakes the sleeper, which must read the new contents. With "other" the
// frame given back is taken at once by memory of the writer, with "file" by a page of another file that nobody maps. For the book
// (verify/book/README.md): our kernel keeps a page of a file that moved by comparing frames, and a frame that somebody else has now must
// not count as the sleeper's. It prints "punch: ok" or "punch: WRONG", and the number of rounds that read an old page.
#define _GNU_SOURCE
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <unistd.h>
#define N 64
int main(int c, char **v) {
  int rounds = c > 1 ? atoi(v[1]) : 2000, other = c > 2 ? 1 + !strcmp(v[2], "file") : 0, go[2], ack[2], st;
  static char *ring[32];
  char x = 0;
  int f = open("/tmp/punch", O_RDWR | O_CREAT | O_TRUNC, 0600), g = open("/tmp/punch-other", O_RDWR | O_CREAT | O_TRUNC, 0600);
  if (f < 0 || g < 0 || ftruncate(f, N * 4096) || pipe(go) || pipe(ack)) return 2;
  for (unsigned i = 0; i < N; i++) if (pwrite(f, &i, 4, i * 4096) != 4) return 2;
  volatile unsigned *a = mmap(0, N * 4096, PROT_READ, MAP_SHARED, f, 0);
  if (a == MAP_FAILED) return 2;
  int pid = fork();
  if (!pid) {
    int bad = 0;
    for (int n = 1; n <= rounds; n++) {
      if (read(go[0], &x, 1) != 1) return 2;
      bad += a[n % N * 1024] != (unsigned)n;
      if (write(ack[1], &x, 1) != 1) return 2;
    }
    printf("punch: %s, %d of %d rounds read an old page\n", bad ? "WRONG" : "ok", bad, rounds);
    return bad != 0;
  }
  for (unsigned n = 1; n <= (unsigned)rounds; n++) {
    if (fallocate(f, FALLOC_FL_PUNCH_HOLE | FALLOC_FL_KEEP_SIZE, n % N * 4096, 4096)) return 2;
    if (other == 2 && pwrite(g, &n, 4, (off_t)n * 4096) != 4) return 2;
    if (other == 1) {
      if (ring[n % 32]) munmap(ring[n % 32], 8 * 4096);
      ring[n % 32] = mmap(0, 8 * 4096, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
      for (int k = 0; k < 8; k++) ring[n % 32][k * 4096] = n;
    }
    if (pwrite(f, &n, 4, n % N * 4096) != 4) return 2;
    if (write(go[1], &x, 1) != 1 || read(ack[0], &x, 1) != 1) return 2;
  }
  waitpid(pid, &st, 0);
  return WIFEXITED(st) ? WEXITSTATUS(st) : 3;
}
