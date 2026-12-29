/* Launches commands and times them. Small and C, so that the harness adds microseconds, not a Python fork.
 *
 *   runner [options] -- argv...            closed loop: one at a time
 *   runner --connect unix:PATH|tcp:PORT --request FILE   the same, against a server (fork servers, snowglob over HTTP)
 *
 * One JSON object per sample on stdout. All times are CLOCK_MONOTONIC ns relative to `start`:
 *   first  first byte of output          last  last byte of output
 *   mark   first time the output contained the string given with --mark (the answer, where a banner comes first)
 *   exit   the launched process was reaped (or the server closed the connection)
 *   gone   every descendant was reaped as well (closed loop only)
 *   cpu    user+system CPU ns of the process and all reaped descendants (closed loop only; excludes kernel threads)
 *   late   how long after its scheduled arrival the launch began (open loop); latency = late + first */
#define _GNU_SOURCE
#include <ctype.h>
#include <errno.h>
#include <fcntl.h>
#include <math.h>
#include <poll.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <grp.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <sys/prctl.h>
#include <sys/resource.h>
#include <sys/socket.h>
#include <sys/syscall.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#define KEEP_OUT 65536
#define MAXFLY 4096
typedef int64_t i64;

static struct { long n, par, hold, maxfly; double secs, rate, timeout; unsigned seed; const char *root, *cwd, *connect, *request, *in, *mark; long uid, floor; int half; } O =
  {.n = 1, .par = 4, .maxfly = 256, .timeout = 60, .uid = -1, .half = 1};
struct job { long id; pid_t pid; int fd, pfd; i64 sched, start, first, mark, last, exit, cpu0, len; uint64_t hash; int status, timed; char *out; };
static char **cmd; static char *req; static size_t reqlen;

static i64 now(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec * 1000000000ll + t.tv_nsec; }
static i64 childcpu(void) { struct rusage r; getrusage(RUSAGE_CHILDREN, &r); return (r.ru_utime.tv_sec + r.ru_stime.tv_sec) * 1000000000ll + (r.ru_utime.tv_usec + r.ru_stime.tv_usec) * 1000ll; }
static void die(const char *m) { fprintf(stderr, "runner: %s: %s\n", m, strerror(errno)); exit(9); }

static int dial(void) {
  int s;
  if (!strncmp(O.connect, "unix:", 5)) {
    struct sockaddr_un a = {.sun_family = AF_UNIX}; strncpy(a.sun_path, O.connect + 5, sizeof a.sun_path - 1);
    s = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0); if (connect(s, (void *)&a, sizeof a)) die("connect");
  } else {
    struct sockaddr_in a = {.sin_family = AF_INET, .sin_port = htons(atoi(O.connect + 4)), .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
    s = socket(AF_INET, SOCK_STREAM | SOCK_CLOEXEC, 0); int one = 1; setsockopt(s, IPPROTO_TCP, TCP_NODELAY, &one, sizeof one);
    if (connect(s, (void *)&a, sizeof a)) die("connect");
  }
  if (write(s, req, reqlen) != (ssize_t)reqlen) die("request");
  if (O.half) shutdown(s, SHUT_WR);
  return s;
}

static void launch(struct job *j, long id, i64 sched) {
  char *out = j->out ? j->out : malloc(KEEP_OUT);
  *j = (struct job){.id = id, .pid = -1, .pfd = -1, .out = out, .hash = 0xcbf29ce484222325ull};
  j->cpu0 = childcpu();
  if (O.connect) { j->start = now(); j->sched = sched ? sched : j->start; j->fd = dial(); fcntl(j->fd, F_SETFL, O_NONBLOCK); return; }
  char *av[512], *own[512]; int k = 0, m = 0;
  for (; cmd[k] && k < 511; k++) { /* "%i" becomes a number unique to this instance */
    char *p = strstr(cmd[k], "%i");
    if (!p) av[k] = cmd[k]; else { if (asprintf(&av[k], "%.*s%d-%ld%s", (int)(p - cmd[k]), cmd[k], getpid(), id, p + 2) < 0) die("asprintf"); own[m++] = av[k]; }
  }
  av[k] = 0;
  int p[2]; if (pipe2(p, O_CLOEXEC)) die("pipe");
  int in = open(O.in ? O.in : "/dev/null", O_RDONLY | O_CLOEXEC); if (in < 0) die("stdin");
  j->start = now(); j->sched = sched ? sched : j->start;
  pid_t c = vfork();
  if (c < 0) die("vfork");
  if (c == 0) {
    syscall(SYS_setpgid, 0, 0); dup2(in, 0); dup2(p[1], 1);
    if (O.root && chroot(O.root)) _exit(126);
    if (chdir(O.cwd ? O.cwd : "/")) _exit(126);
    if (O.uid >= 0) { gid_t g = O.uid; syscall(SYS_setgroups, 1, &g); syscall(SYS_setgid, g); syscall(SYS_setuid, O.uid); }
    execvp(av[0], av); _exit(127);
  }
  close(p[1]); close(in); j->pid = c; j->fd = p[0]; fcntl(j->fd, F_SETFL, O_NONBLOCK);
  j->pfd = syscall(SYS_pidfd_open, c, 0); if (j->pfd < 0) die("pidfd_open");
  while (m) free(own[--m]);
}

static void kids(void (*f)(pid_t)) {
  FILE *h = fopen("/proc/self/task/self/children", "r"); char b[64]; snprintf(b, sizeof b, "/proc/self/task/%d/children", getpid());
  if (!h) h = fopen(b, "r");
  if (!h) return;
  int p; while (fscanf(h, "%d", &p) == 1) f(p); fclose(h);
}
static void kill9(pid_t p) { kill(-p, SIGKILL); kill(p, SIGKILL); }

/* returns 1 when the job is finished */
static int step(struct job *j, short rout, short rpid) {
  if (rout) for (;;) {
    char b[65536]; ssize_t r = read(j->fd, b, sizeof b);
    if (r > 0) {
      i64 t = now(); if (!j->first) j->first = t; j->last = t;
      for (ssize_t i = 0; i < r; i++) j->hash = (j->hash ^ (unsigned char)b[i]) * 0x100000001b3ull;
      if (j->len < KEEP_OUT) memcpy(j->out + j->len, b, (size_t)(j->len + r > KEEP_OUT ? KEEP_OUT - j->len : r));
      j->len += r;
      if (O.mark && !j->mark && memmem(j->out, j->len < KEEP_OUT ? j->len : KEEP_OUT, O.mark, strlen(O.mark))) j->mark = t;
      if (r < (ssize_t)sizeof b) break;
    } else if (r < 0 && errno == EAGAIN) break;
    else { close(j->fd); j->fd = -1; if (O.connect && !j->exit) j->exit = now(); break; }
  }
  if (rpid) {
    int st; if (waitpid(j->pid, &st, WNOHANG) == j->pid) { j->exit = now(); j->status = WIFEXITED(st) ? WEXITSTATUS(st) : 128 + WTERMSIG(st); close(j->pfd); j->pfd = -1; }
  }
  if (!j->timed && now() - j->start > (i64)(O.timeout * 1e9)) { j->timed = 1; if (j->pid > 0) { kill9(j->pid); kids(kill9); } else if (j->fd >= 0) { close(j->fd); j->fd = -1; j->exit = now(); } }
  return j->exit && (j->fd < 0 || j->timed);
}

static void print(struct job *j, i64 gone, int closed) {
  long keep = j->len < KEEP_OUT ? j->len : KEEP_OUT; if (keep > 8192) keep = 8192; /* longer output is checked by hash */
#define REL(x) (long long)((x) ? (x) - j->start : -1)
  printf("{\"id\":%ld,\"first\":%lld,\"mark\":%lld,\"last\":%lld,\"exit\":%lld,\"status\":%d,\"timeout\":%d,\"late\":%lld,\"len\":%lld,\"fnv\":\"%016llx\"", j->id, REL(j->first), REL(j->mark), REL(j->last), REL(j->exit), j->status, j->timed,
         (long long)(j->start - j->sched), (long long)j->len, (unsigned long long)j->hash);
  if (closed) printf(",\"gone\":%lld,\"cpu\":%lld", REL(gone), (long long)(childcpu() - j->cpu0));
  printf(",\"out\":\"");
  for (long i = 0; i < keep; i++) { unsigned char c = j->out[i]; if (c == '"' || c == '\\') printf("\\%c", c); else if (c >= 32 && c < 127) putchar(c); else printf("\\u%04x", c); }
  printf("\"}\n"); fflush(stdout);
}

/* after the main process: wait for stragglers so that teardown and CPU are complete. A daemon that never leaves is killed after 5 s. */
static i64 reap_all(void) {
  if (O.connect) return now();
  i64 t = now(); int killed = 0;
  for (;;) { pid_t p = waitpid(-1, 0, WNOHANG); if (p < 0) break; if (p == 0) { if (!killed && now() - t > 5000000000ll) { kids(kill9); killed = 1; } usleep(20); } }
  return now();
}

static void wait_jobs(struct job *js, int n, i64 until) {
  static struct pollfd pf[2 * MAXFLY];
  for (int i = 0; i < n; i++) { pf[2 * i] = (struct pollfd){js[i].fd, POLLIN, 0}; pf[2 * i + 1] = (struct pollfd){js[i].pfd, POLLIN, 0}; }
  i64 d = until - now(); if (d < 0) d = 0; if (d > 200000000) d = 200000000;
  struct timespec ts = {d / 1000000000, d % 1000000000}; ppoll(pf, 2 * n, &ts, 0);
  for (int i = 0; i < n; i++) js[i].status |= step(&js[i], pf[2 * i].revents, pf[2 * i + 1].revents) ? 1 << 16 : 0;
}
#define DONE(j) ((j).status >> 16 & 1)

int main(int argc, char **argv) {
  int i = 1;
  for (; i < argc && strcmp(argv[i], "--"); i++) {
#define OPT(s, e) if (!strcmp(argv[i], s) && i + 1 < argc) { const char *v = argv[++i]; e; continue; }
    OPT("--n", O.n = atol(v)) OPT("--seconds", O.secs = atof(v)) OPT("--timeout", O.timeout = atof(v)) OPT("--chroot", O.root = v) OPT("--cwd", O.cwd = v) OPT("--uid", O.uid = atol(v))
    OPT("--stdin", O.in = v) OPT("--connect", O.connect = v) OPT("--request", O.request = v) OPT("--no-half-close", O.half = 0; (void)v) OPT("--open", O.rate = atof(v)) OPT("--seed", O.seed = atoi(v))
    OPT("--max-inflight", O.maxfly = atol(v)) OPT("--mark", O.mark = v) OPT("--hold", O.hold = atol(v)) OPT("--mem-floor", O.floor = atol(v)) OPT("--par", O.par = atol(v))
    fprintf(stderr, "runner: bad option %s\n", argv[i]); return 9;
  }
  cmd = argv + i + (i < argc);
  if (O.connect) { FILE *f = fopen(O.request, "r"); if (!f) die("request file"); req = malloc(1 << 20); reqlen = fread(req, 1, 1 << 20, f); fclose(f); signal(SIGPIPE, SIG_IGN); }
  else if (!*cmd) { fprintf(stderr, "runner: no command\n"); return 9; }
  prctl(PR_SET_CHILD_SUBREAPER, 1);
  struct rlimit rl = {65536, 65536}; setrlimit(RLIMIT_NOFILE, &rl);
  static struct job js[MAXFLY];

  if (O.hold) { /* start N instances, keep them alive until a line arrives on stdin, then kill them all */
    signal(SIGPIPE, SIG_IGN); /* if the harness dies, still kill the instances */
    long up = 0, begun = 0; int live = 0; i64 t0 = now(); struct job *all = calloc(O.hold, sizeof *all); const char *why = "";
    while (up < O.hold) {
      while (begun < O.hold && live < O.par) { launch(&all[begun], begun, 0); begun++; live++; }
      static struct pollfd pf[64]; int k = 0; long idx[64];
      for (long q = 0; q < begun && k < 64; q++) if (!all[q].first) { idx[k] = q; pf[k++] = (struct pollfd){all[q].fd, POLLIN, 0}; }
      poll(pf, k, 1000);
      for (int q = 0; q < k; q++) if (pf[q].revents) { step(&all[idx[q]], 1, 0); if (all[idx[q]].first) { up++; live--; } else if (all[idx[q]].fd < 0) { why = "instance exited early"; goto held; } }
      FILE *m = fopen("/proc/meminfo", "r"); long av = 0; char l[128]; while (fgets(l, sizeof l, m)) if (sscanf(l, "MemAvailable: %ld", &av) == 1) break; fclose(m);
      if (av < O.floor) { why = "stopped: out of memory budget"; break; }
      if (now() - t0 > (i64)(O.timeout * 1e9)) { why = "timeout"; break; }
    }
  held:
    printf("{\"up\":%ld,\"wall\":%lld,\"why\":\"%s\"}\n", up, (long long)(now() - t0), why); fflush(stdout);
    char b[8]; if (read(0, b, 1)) {}
    i64 t = now();
    if (O.connect) { for (long q = 0; q < begun; q++) close(all[q].fd); }
    else { while (waitpid(-1, 0, WNOHANG) >= 0) { kids(kill9); usleep(200); } }
    printf("{\"teardown\":%lld}\n", (long long)(now() - t)); return 0;
  }

  i64 t0 = now();
  if (O.rate == 0) {
    for (long k = 0; k < O.n; k++) {
      if (O.secs && k && now() - t0 > (i64)(O.secs * 1e9)) break;
      launch(js, k, 0); while (!DONE(js[0])) wait_jobs(js, 1, now() + 100000000);
      js[0].status &= 0xffff; print(js, reap_all(), 1); if (js[0].fd >= 0) close(js[0].fd);
    }
    return 0;
  }
  /* open loop: Poisson arrivals fixed in advance; latency counts from the scheduled arrival, so a stall is charged to every request it delays */
  srand48(O.seed); i64 next = t0 + 50000000; long sent = 0, shed = 0; int live = 0;
  while (sent < O.n || live) {
    while (sent < O.n && now() >= next) {
      if (live < O.maxfly && live < MAXFLY) launch(&js[live++], sent, next); else shed++;
      sent++; next += (i64)(-log(1 - drand48()) / O.rate * 1e9);
    }
    wait_jobs(js, live, sent < O.n ? next : now() + 100000000);
    for (int k = 0; k < live;) if (DONE(js[k])) { js[k].status &= 0xffff; print(&js[k], 0, 0); struct job t = js[k]; js[k] = js[--live]; js[live] = t; } else k++;
  }
  i64 wall = now() - t0; reap_all();
  printf("{\"shed\":%ld,\"wall\":%lld}\n", shed, (long long)wall); return 0;
}
