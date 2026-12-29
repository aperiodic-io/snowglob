// back: for `pk returns`. One process changes what another one, asleep, has mapped, and wakes it 3 ms later: 64 pages of a file, mapped
// shared and private, and a shared page. The sleeper has kept 8 MB of its own, of which it changes a page each round. It prints the number
// of the round and whether everything is of that round.
#define _GNU_SOURCE
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>
#define N 64
#define M 2048
int main(void) {
  int f = open("/tmp/back", O_RDWR | O_CREAT | O_TRUNC, 0600), go[2], ack[2]; char x = 0;
  if (f < 0 || ftruncate(f, N * 4096) || pipe(go) || pipe(ack)) return 2;
  volatile unsigned *s = mmap(0, 4096, 3, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
  volatile unsigned *a = mmap(0, N * 4096, PROT_READ, MAP_SHARED, f, 0), *b = mmap(0, N * 4096, PROT_READ, MAP_PRIVATE, f, 0);
  if (!fork()) {
    volatile unsigned *own = mmap(0, M * 4096, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    for (int i = 0; i < M; i++) own[i * 1024] = i ^ 0x5a5a5a5a;
    for (unsigned n = 1;; n++) {
      if (read(go[0], &x, 1) != 1) return 2;
      int old = s[0] != n, bad = 0;
      for (int i = 0; i < N; i++) old += (a[i * 1024] != n) + (b[i * 1024] != n);
      // Page i was last changed in the largest round before this one that ends in i.
      for (int i = 0; i < M; i++) { unsigned k = (n - 1) / M * M + i; if (k > n - 1) k = k >= M ? k - M : 0; bad += own[i * 1024] != (k ? k * 2654435761u : i ^ 0x5a5a5a5a); }
      own[n % M * 1024] = n * 2654435761u;
      char t[80]; int l = sprintf(t, "%u %s %d old, %d of its own wrong\n", n, old || bad ? "WRONG" : "ok", old, bad);
      if (write(1, t, l) != l || write(ack[1], &x, 1) != 1) return 2;
    }
  }
  for (unsigned n = 1;; n++) {
    s[0] = n;
    for (int i = 0; i < N; i++) if (pwrite(f, &n, 4, i * 4096) != 4) return 2;
    usleep(3000);
    if (write(go[1], &x, 1) != 1 || read(ack[0], &x, 1) != 1) return 2;
  }
}
