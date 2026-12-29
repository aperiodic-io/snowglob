/* Resident command runner for the alternatives, like the agent process that sandbox products put into their machines:
 * it saves them `runc exec`, `runsc exec` or a new bwrap per command. It is process 1 of the container.
 * stdin:  u32 id, u32 length, command.   stdout: u32 id, i32 exit code, u32 length, output (stdout and stderr together). */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>
#define N 32
static struct { uint32_t id; pid_t pid; int fd, code, done; char *buf; size_t len, cap; } job[N];

static int all(int wr, int fd, void *p, size_t n) {
  for (char *c = p; n;) {
    ssize_t r = wr ? write(fd, c, n) : read(fd, c, n);
    if (r < 0 && errno == EINTR) continue;
    if (r <= 0) return 0;
    c += r, n -= r;
  }
  return 1;
}
static int drain(int i) { /* 0 at end of file */
  for (;;) {
    if (job[i].cap - job[i].len < 65536 && !(job[i].buf = realloc(job[i].buf, job[i].cap = job[i].cap * 2 + 131072))) _exit(9);
    ssize_t r = read(job[i].fd, job[i].buf + job[i].len, job[i].cap - job[i].len);
    if (r > 0) job[i].len += r;
    else return r < 0 && (errno == EAGAIN || errno == EINTR);
  }
}
static int sig[2];
static void chld(int s) { int e = errno; (void)s; (void)!write(sig[1], "", 1); errno = e; }

int main(void) {
  (void)!pipe2(sig, O_CLOEXEC | O_NONBLOCK);
  struct sigaction sa = {.sa_handler = chld, .sa_flags = SA_RESTART};
  sigaction(SIGCHLD, &sa, 0);
  fcntl(0, F_SETFD, FD_CLOEXEC), fcntl(1, F_SETFD, FD_CLOEXEC);
  for (;;) {
    struct pollfd p[N + 2] = {{0, POLLIN, 0}, {sig[0], POLLIN, 0}};
    int at[N + 2], n = 2;
    for (int i = 0; i < N; i++)
      if (job[i].pid && job[i].fd >= 0) at[n] = i, p[n++] = (struct pollfd){job[i].fd, POLLIN, 0};
    if (poll(p, n, -1) < 0) continue;
    if (p[1].revents) {
      char b[64];
      int st;
      while (read(sig[0], b, sizeof b) > 0) {}
      for (pid_t q; (q = waitpid(-1, &st, WNOHANG)) > 0;)
        for (int i = 0; i < N; i++)
          if (job[i].pid == q) job[i].done = 1, job[i].code = WIFEXITED(st) ? WEXITSTATUS(st) : 128 + WTERMSIG(st);
    }
    for (int k = 2; k < n; k++)
      if (p[k].revents && !drain(at[k])) close(job[at[k]].fd), job[at[k]].fd = -1;
    for (int i = 0; i < N; i++)
      if (job[i].pid && job[i].done) { /* finished when the command exits, whatever its background children hold open */
        if (job[i].fd >= 0) drain(i), close(job[i].fd);
        uint32_t h[3] = {job[i].id, job[i].code, job[i].len};
        if (!all(1, 1, h, 12) || !all(1, 1, job[i].buf, job[i].len)) return 0;
        free(job[i].buf);
        memset(&job[i], 0, sizeof job[i]);
      }
    if (p[0].revents) {
      uint32_t h[2];
      int i = 0, o[2];
      if (!all(0, 0, h, 8)) return 0;
      char *cmd = calloc(1, h[1] + 1);
      if (!cmd || !all(0, 0, cmd, h[1])) return 1;
      while (i < N && job[i].pid) i++;
      if (i == N || pipe2(o, O_CLOEXEC)) return 2;
      fcntl(o[0], F_SETFL, O_NONBLOCK);
      job[i].id = h[0], job[i].fd = o[0];
      if (!(job[i].pid = fork())) {
        setsid();
        int nul = open("/dev/null", O_RDONLY);
        dup2(nul, 0), dup2(o[1], 1), dup2(o[1], 2);
        if (chdir("/work")) {}
        execl("/bin/sh", "sh", "-c", cmd, (char *)0);
        _exit(127);
      }
      close(o[1]);
      free(cmd);
    }
  }
}
