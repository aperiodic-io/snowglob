// Stopped and continued again and again, while a thread that is not the leader replaces the program, twelve times in a row.
#define _GNU_SOURCE
#include <pthread.h>
#include <sched.h>
#include <signal.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>
static atomic_int go = 1;
static char *left;
static void *work(void *a) {
  uint64_t x = (uintptr_t)a + 1;
  int n = 0;
  while (atomic_load(&go)) {
    for (int i = 0; i < 500; i++) x = x * 6364136223846793005ULL + 1;
    syscall(SYS_gettid);
    if ((x & 7) == 0) sched_yield();
    /* a thread that is not the leader replaces the program */
    if ((uintptr_t)a == 1 && ++n == 300) execl("/t", "/t", left, (char *)0);
  }
  return 0;
}
int main(int argc, char **argv) {
  if (argc > 1) {
    int k = atoi(argv[1]);
    // Twelve programs at least, and more until the test has saved often enough and made /stop.
    if (k == 0 && access("/stop", F_OK) == 0) return 0;
    if (k == 0) k = 12;
    static char b[16];
    snprintf(b, sizeof b, "%d", k - 1);
    left = b;
    pthread_t t[3];
    for (uintptr_t i = 0; i < 3; i++) pthread_create(&t[i], 0, work, (void *)i);
    for (;;) pause();
  }
  pid_t c = fork();
  if (c == 0) { execl("/t", "/t", "12", (char *)0); _exit(3); }
  int st, failed = 0;
  for (;;) {
    kill(c, SIGSTOP);
    kill(c, SIGCONT);
    sched_yield();
    pid_t r = waitpid(c, &st, WNOHANG);
    if (r == c) break;
  }
  if (!WIFEXITED(st) || WEXITSTATUS(st)) failed = 1;
  puts(failed ? "failed" : "ok");
  return failed;
}
