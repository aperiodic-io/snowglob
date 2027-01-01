// Stopped and continued again and again, while its threads wait for each other, for time and for signals.
#define _GNU_SOURCE
#include <linux/futex.h>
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
#include <time.h>
#include <unistd.h>

#define ROUNDS 20000

static atomic_int *state;
static pthread_mutex_t mu = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t cv = PTHREAD_COND_INITIALIZER;
static atomic_int word;

static void heard(int s) { (void)s; }

static void *pingpong(void *arg) {
  uint64_t x = (uintptr_t)arg + 1;
  while (!atomic_load(&state[0])) {
    for (int i = 0; i < 300; i++) x = x * 6364136223846793005ULL + 1;
    pthread_mutex_lock(&mu);
    pthread_cond_signal(&cv);
    struct timespec ts;
    clock_gettime(CLOCK_REALTIME, &ts);
    ts.tv_nsec += 20000;
    if (ts.tv_nsec >= 1000000000) ts.tv_sec++, ts.tv_nsec -= 1000000000;
    pthread_cond_timedwait(&cv, &mu, &ts);
    pthread_mutex_unlock(&mu);
  }
  pthread_mutex_lock(&mu);
  pthread_cond_broadcast(&cv);
  pthread_mutex_unlock(&mu);
  return (void *)x;
}

static void *sleeper(void *arg) {
  (void)arg;
  while (!atomic_load(&state[0])) {
    struct timespec ts = {0, 5000};
    nanosleep(&ts, 0);
    atomic_fetch_add(&word, 1);
    syscall(SYS_futex, &word, FUTEX_WAKE_PRIVATE, 1, 0, 0, 0);
  }
  return 0;
}

static void *waiter(void *arg) {
  (void)arg;
  while (!atomic_load(&state[0])) {
    int v = atomic_load(&word);
    struct timespec ts = {0, 30000};
    syscall(SYS_futex, &word, FUTEX_WAIT_PRIVATE, v, &ts, 0, 0);
  }
  return 0;
}

static void *signaller(void *arg) {
  pthread_t *t = arg;
  while (!atomic_load(&state[0])) {
    pthread_kill(*t, SIGUSR1);
    sched_yield();
  }
  return 0;
}

int main(void) {
  state = mmap(0, 4096, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
  if (state == MAP_FAILED) return 2;
  pid_t child = fork();
  if (child < 0) return 2;
  if (child == 0) {
    signal(SIGUSR1, heard);
    pthread_t t[6];
    if (pthread_create(&t[0], 0, pingpong, (void *)0) || pthread_create(&t[1], 0, pingpong, (void *)1) ||
        pthread_create(&t[2], 0, sleeper, 0) || pthread_create(&t[3], 0, waiter, 0) || pthread_create(&t[4], 0, waiter, 0) ||
        pthread_create(&t[5], 0, signaller, &t[3]))
      _exit(2);
    // The one that sends first: the thread it sends to must still be there.
    for (int i = 5; i >= 0; i--) {
      if (pthread_join(t[i], 0)) _exit(2);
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
    if (i & 1) sched_yield();
  }
  atomic_store(&state[0], 1);
  int status;
  if (waitpid(child, &status, 0) != child || !WIFEXITED(status) || WEXITSTATUS(status)) failed = 1;
  puts(failed ? "failed" : "ok");
  return failed;
}
