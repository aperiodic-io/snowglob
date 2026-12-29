// Attack 2 on faults' account (arch-faults purse.rs send()/smp.rs send_away): the purse `work()` thread
// pauses/fetches ONE job at a time, and send_away() spins `while !self.rest() { sleep 200us }`. rest()
// returns true only when every CPU is "away" and the confined processes were retired. A job that is slow
// to reach rest after freeze -- many threads, each mapping and touching memory -- lengthens the single
// serial send_away on the purse thread, during which NO other job can be paused OR fetched: the whole
// account stalls for every tenant (rule 5 liveness). Measure: the time the purse thread spends in this
// job's pause (COUNT.send_ms delta / the harness clock) and whether neighbour jobs make progress meanwhile.
// CONTROL: a single-threaded job of the same memory pauses quickly -> neighbours keep progressing.
//
// args: manythreads THREADS MIB  (default 64 threads, 32 MiB each)
#define _GNU_SOURCE
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>
static long mib;
static void *worker(void *_){
  size_t n = (size_t)mib << 20;
  char *p = mmap(0, n, PROT_READ|PROT_WRITE, MAP_PRIVATE|MAP_ANONYMOUS, -1, 0);
  if (p == MAP_FAILED) return 0;
  for (;;){ for (size_t i = 0; i < n; i += 4096) p[i] += 1; }   // never rests willingly
  return 0;
}
int main(int argc, char **argv){
  long t = argc > 1 ? atol(argv[1]) : 64;
  mib = argc > 2 ? atol(argv[2]) : 32;
  printf("manythreads: %ld threads x %ld MiB, each spinning on its own memory\n", t, mib); fflush(stdout);
  pthread_t *th = calloc(t, sizeof *th);
  for (long i = 0; i < t; i++) pthread_create(&th[i], 0, worker, 0);
  for (long i = 0; i < t; i++) pthread_join(th[i], 0);
  return 0;
}
