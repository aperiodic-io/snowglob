#define _GNU_SOURCE
#include <pthread.h>
#include <sched.h>
#include <signal.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <sys/types.h>
#include <sys/wait.h>
#include <unistd.h>

#define THREADS 4
#define ROUNDS 30000

static atomic_int *state;

static void *work(void *arg) {
  uintptr_t n = (uintptr_t)arg;
  uint64_t x = n + 1;
  while (!atomic_load_explicit(&state[0], memory_order_relaxed)) {
    for (int i = 0; i < 1000; i++) x = x * 6364136223846793005ULL + 1442695040888963407ULL;
    syscall(SYS_getpid);
    syscall(SYS_gettid);
    if ((x & 15) == 0) sched_yield();
  }
  return (void *)x;
}

int main(void) {
  state = mmap(0, 4096, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
  if (state == MAP_FAILED) return 2;
  pid_t child = fork();
  if (child < 0) return 2;
  if (child == 0) {
    pthread_t threads[THREADS];
    for (uintptr_t i = 0; i < THREADS; i++) {
      if (pthread_create(&threads[i], 0, work, (void *)i)) _exit(2);
    }
    for (int i = 0; i < THREADS; i++) {
      if (pthread_join(threads[i], 0)) _exit(2);
    }
    _exit(0);
  }
  int failed = 0;
  // At least ROUNDS, and on until the test has saved often enough and made /stop.
  for (int i = 0; i < ROUNDS || access("/stop", F_OK); i++) {
    if (kill(child, SIGSTOP) || kill(child, SIGCONT)) {
      failed = 1;
      break;
    }
    sched_yield();
  }
  atomic_store_explicit(&state[0], 1, memory_order_relaxed);
  int status;
  if (waitpid(child, &status, 0) != child || !WIFEXITED(status) || WEXITSTATUS(status)) failed = 1;
  puts(failed ? "failed" : "ok");
  return failed;
}
