// clone3 making threads and new namespaces, compared with Linux. The pidfd of a thread is not here: see clone3.c.
#define _GNU_SOURCE
#include <errno.h>
#include <pthread.h>
#include <sched.h>
#include <signal.h>
#include <spawn.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <poll.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>
typedef uint64_t u;
struct A { u flags, pidfd, child_tid, parent_tid, exit_signal, stack, stack_size, tls, set_tid, set_tid_size, cgroup; };
static const char *er(long r) { return r < 0 ? strerrorname_np(-r) : "ok"; }
static volatile int tid_word, ctid = 1;
// The child leaves at once, without touching a stack.
static long thr(struct A *a, long size) {
  long r;
  __asm__ volatile("syscall; test %%eax,%%eax; jnz 1f; xor %%edi,%%edi; mov $60,%%eax; syscall; 1:" : "=a"(r) : "a"(435L), "D"(a), "S"(size) : "rcx", "r11", "memory");
  return r;
}
static void *add(void *p) { __atomic_add_fetch((int *)p, 1, 5); return p; }
int main(void) {
  setbuf(stdout, 0);
  char *stk = mmap(0, 65536, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
  u tf = CLONE_VM | CLONE_FS | CLONE_FILES | CLONE_SIGHAND | CLONE_THREAD | CLONE_SYSVSEM;
  struct A a = {.flags = tf | CLONE_PARENT_SETTID | CLONE_CHILD_CLEARTID, .parent_tid = (u)&tid_word, .child_tid = (u)&ctid, .stack = (u)stk, .stack_size = 65536};
  long r = thr(&a, 88);
  while (ctid) usleep(1000);
  printf("thread: %s tid written %d\n", er(r), r > 0 && tid_word == r);
  a = (struct A){.flags = tf, .exit_signal = SIGCHLD, .stack = (u)stk, .stack_size = 65536};
  printf("thread with exit_signal: %s\n", er(thr(&a, 88)));
  usleep(20000);
  pthread_t t[50]; int n = 0;
  for (int i = 0; i < 50; i++) pthread_create(&t[i], 0, add, &n);
  for (int i = 0; i < 50; i++) pthread_join(t[i], 0);
  printf("pthreads %d\n", n);
  // new spaces, numbers on both sides
  int p[2]; pipe(p);
  static int cw, pw, fw; cw = pw = fw = -1;
  a = (struct A){.flags = CLONE_NEWUSER | CLONE_NEWPID | CLONE_NEWNS | CLONE_NEWUTS | CLONE_NEWIPC | CLONE_PIDFD | CLONE_PARENT_SETTID | CLONE_CHILD_SETTID, .exit_signal = SIGCHLD, .pidfd = (u)&fw, .parent_tid = (u)&pw, .child_tid = (u)&cw};
  r = syscall(435, &a, 88);
  if (!r) {
    int v[4] = {getpid(), getppid(), getuid(), cw}; write(p[1], v, 16);
    struct A b = {.flags = CLONE_PARENT}; long q = syscall(435, &b, 88); if (!q) _exit(0);
    int e = q < 0 ? errno : 0; write(p[1], &e, 4); _exit(5);
  }
  int v[5] = {0}; read(p[0], v, 16); read(p[0], v + 4, 4);
  int st = 0; struct pollfd pf = {fw, POLLIN}; int pr = poll(&pf, 1, 2000);
  waitpid(r, &st, 0);
  printf("spaces: %s pid %d ppid %d uid %d ctid %d; parent from init %s; ptid %d ctid here %d; pidfd %d %x\n", er(r), v[0], v[1], v[2], v[3], er(-v[4]), pw == r, cw, pr, st);
  a = (struct A){.flags = tf | CLONE_NEWPID, .stack = (u)stk, .stack_size = 65536};
  printf("thread in new pid space: %s\n", er(thr(&a, 88)));
  a = (struct A){.flags = tf | CLONE_NEWUSER, .stack = (u)stk, .stack_size = 65536};
  printf("thread in new user space: %s\n", er(thr(&a, 88)));
  return 0;
}
