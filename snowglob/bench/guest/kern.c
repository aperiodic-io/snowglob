/* The guest micro-kernels. One source, compiled by one compiler for x86-64, riscv64 and wasm32.
 *
 * Every timed kernel prints "start\n", works, and prints "done <checksum>\n". The harness times the gap between
 * the two on the HOST clock, so a guest clock that lies cannot help, and start-up is separated from work.
 * Checksums are compared with a reference built by another compiler (gcc) for the host. */
#include <errno.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#ifndef __wasi__
#include <signal.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <sys/wait.h>
#endif

typedef uint64_t u64;
typedef uint32_t u32;

static void out(const char *s) { size_t n = strlen(s); while (n) { ssize_t w = write(1, s, n); if (w <= 0) _exit(3); s += w; n -= w; } }
static u64 rng(u64 *s) { *s ^= *s << 13; *s ^= *s >> 7; *s ^= *s << 17; return *s; }
#define KEEP(x) __asm__ volatile("" : "+r"(x))

/* add, shift, xor, multiply; no memory */
static u64 k_int(u64 n) {
  u64 a = 1, b = 0x9e3779b97f4a7c15ull, c = 7;
  for (u64 i = 0; i < n; i++) { a = a * 6364136223846793005ull + i; b ^= a >> 29; c += (b << 3) - (c >> 5); KEEP(c); }
  return a ^ b ^ c;
}
/* dependent loads over 8 MiB: TLB and cache misses (software TLBs hurt here) */
static u64 k_chase(u64 n) {
  enum { SLOTS = 1 << 20 };
  static u64 t[SLOTS];
  for (u32 i = 0; i < SLOTS; i++) t[i] = i;
  u64 s = 42;
  for (u32 i = SLOTS - 1; i > 0; i--) { u32 j = rng(&s) % i; u64 x = t[i]; t[i] = t[j]; t[j] = x; } /* one cycle (Sattolo) */
  u64 p = 0, h = 0;
  for (u64 i = 0; i < n; i++) { p = t[p]; h += p ^ i; }
  return h;
}
/* unpredictable branches and an indirect jump per step: a toy bytecode interpreter */
static u64 k_branchy(u64 n) {
  static unsigned char prog[4096];
  u64 s = 99, acc = 1, aux = 3;
  for (int i = 0; i < 4096; i++) prog[i] = rng(&s) >> 40 & 7;
  for (u64 i = 0, pc = 0; i < n; i++, pc = (pc + 1) & 4095) {
    switch (prog[pc]) {
      case 0: acc += aux; break;
      case 1: acc ^= acc >> 7; break;
      case 2: if (acc & 1) pc += 3; break;
      case 3: aux += acc << 1; break;
      case 4: if (aux & 4) acc -= i; else acc += 11; break;
      case 5: { u64 x = acc; acc = aux; aux = x; } break;
      case 6: acc *= 31; break;
      default: if ((acc ^ aux) & 16) pc ^= 64; break;
    }
  }
  return acc ^ aux;
}
/* double add, mul, div, sqrt: compiled with -ffp-contract=off so every ISA gives identical bits */
static u64 k_float(u64 n) {
  double x = 0.5, y = 1.25, z = 0.0;
  for (u64 i = 0; i < n; i++) {
    x = x * 1.0000001 + 0.3; y = (y + x) / (1.0 + y * 0.5); z += __builtin_sqrt(x) - y;
    if (x > 1e6) x *= 1e-6;
  }
  u64 r; memcpy(&r, &z, 8); return r;
}
/* libc memcpy, 64 KiB blocks, n blocks */
static u64 k_memcpy(u64 n) {
  static unsigned char a[1 << 16], b[1 << 16];
  for (u32 i = 0; i < sizeof a; i++) a[i] = i * 7;
  u64 h = 0;
  for (u64 i = 0; i < n; i++) { a[i & 0xffff] ^= i; memcpy(b, a, sizeof a); h = h * 31 + b[(i * 4099) & 0xffff]; __asm__ volatile("" : : "r"(b) : "memory"); }
  return h;
}
/* the cheapest syscall whose answer can be checked: lseek on a bad descriptor */
static u64 k_syscall(u64 n) {
  u64 h = 0;
  for (u64 i = 0; i < n; i++) { errno = 0; if (lseek(-1, 0, SEEK_CUR) == -1 && errno == EBADF) h++; }
  return h;
}
/* a blend, used for the "total time for D of native work" sweep */
static u64 k_mix(u64 n) {
  static u32 t[4096];
  u64 s = 7, h = 0;
  for (int i = 0; i < 4096; i++) t[i] = rng(&s);
  for (u64 i = 0; i < n; i++) {
    u64 r = rng(&s); u32 *p = &t[r & 4095];
    if (r & 0x10000) *p += (u32)h; else h ^= *p * 0x9e3779b1ull;
    h += r >> 33;
  }
  return h;
}
#ifndef __wasi__
static u64 k_fork(u64 n) {
  u64 h = 0;
  for (u64 i = 0; i < n; i++) {
    pid_t p = fork();
    if (p == 0) _exit(i & 63);
    int st; if (p < 0 || waitpid(p, &st, 0) != p || !WIFEXITED(st)) { out("fork failed\n"); _exit(4); }
    h = h * 3 + WEXITSTATUS(st);
  }
  return h;
}
static u64 k_pipe(u64 n) {
  int a[2], b[2]; unsigned char c = 1; u64 h = 0;
  if (pipe(a) || pipe(b)) _exit(5);
  pid_t p = fork();
  if (p < 0) { out("fork failed\n"); _exit(4); }
  if (p == 0) { close(a[1]); close(b[0]); while (read(a[0], &c, 1) == 1) { c = c * 5 + 1; if (write(b[1], &c, 1) != 1) break; } _exit(0); }
  close(a[0]); close(b[1]);
  for (u64 i = 0; i < n; i++) { if (write(a[1], &c, 1) != 1 || read(b[0], &c, 1) != 1) _exit(6); h = h * 31 + c; }
  close(a[1]); waitpid(p, 0, 0);
  return h;
}
#endif

static int run(const char *k, u64 n) {
  static const struct { const char *name; u64 (*f)(u64); } K[] = {
    {"int", k_int}, {"chase", k_chase}, {"branchy", k_branchy}, {"float", k_float}, {"memcpy", k_memcpy}, {"syscall", k_syscall}, {"mix", k_mix},
#ifndef __wasi__
    {"fork", k_fork}, {"pipe", k_pipe},
#endif
  };
  for (unsigned i = 0; i < sizeof K / sizeof *K; i++) if (!strcmp(K[i].name, k)) {
    char b[64]; out("start\n"); u64 h = K[i].f(n); snprintf(b, sizeof b, "done %016llx\n", (unsigned long long)h); out(b); return 0;
  }
  out("unsupported kernel\n"); return 2;
}

/* Branch-and-explore. State: mb MiB, every page written. A variant changes `touch` pages and prints a checksum over those
 * pages plus one word of every page, so a variant with torn or missing state cannot pass. */
static u64 *state; static u64 pages;
static void build(u64 mb) {
  pages = mb * 256; state = aligned_alloc(4096, pages * 4096); u64 s = 1234;
  for (u64 i = 0; i < pages; i++) for (int j = 0; j < 512; j += 8) state[i * 512 + j] = rng(&s);
}
static void variant(u64 v, u64 touch) {
  u64 s = v * 77 + 5, h = v; char b[64];
  for (u64 i = 0; i < touch; i++) { u64 p = rng(&s) % pages; for (int j = 0; j < 512; j++) state[p * 512 + j] += v + j; h = h * 31 + state[p * 512 + 17 * 8]; }
  snprintf(b, sizeof b, "first %llu %016llx\n", (unsigned long long)v, (unsigned long long)h); out(b);
  for (u64 i = 0; i < pages; i++) h = h * 31 + state[i * 512 + 8];
  snprintf(b, sizeof b, "full %llu %016llx\n", (unsigned long long)v, (unsigned long long)h); out(b);
}

#ifndef __wasi__
static void nap(void) { struct timespec t = {0, 50000}; nanosleep(&t, 0); }
/* warm parent: one request per connection, handled in a forked child whose stdout is the socket.
 * Request: "KERNEL N\n" | "echo TEXT\n" | "variant V TOUCH\n" | "idle\n" */
static int serve(const char *path) {
  signal(SIGCHLD, SIG_IGN);
  int s = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0); struct sockaddr_un a = {.sun_family = AF_UNIX};
  strncpy(a.sun_path, path, sizeof a.sun_path - 1); unlink(path);
  if (bind(s, (void *)&a, sizeof a) || listen(s, 1024)) { perror("serve"); return 1; }
  out("ready\n");
  for (;;) {
    int c = accept(s, 0, 0); if (c < 0) continue;
    if (fork() == 0) {
      char b[4096]; ssize_t n = read(c, b, sizeof b - 1); if (n <= 0) _exit(1); b[n] = 0; dup2(c, 1); close(c); close(s);
      signal(SIGCHLD, SIG_DFL);
      char *sp = strchr(b, ' '), *nl = strchr(b, '\n'); if (nl) *nl = 0;
      if (!strcmp(b, "idle")) { out("ready\n"); char x; while (read(1, &x, 1) > 0) {} _exit(0); }
      if (!sp) _exit(1);
      *sp++ = 0;
      if (!strcmp(b, "echo")) { out(sp); out("\n"); _exit(0); }
      if (!strcmp(b, "variant")) { char *e; u64 v = strtoull(sp, &e, 10); variant(v, strtoull(e, 0, 10)); _exit(0); }
      _exit(run(b, strtoull(sp, 0, 10)));
    }
    close(c);
  }
}
#endif

int main(int argc, char **argv) {
  const char *k = argc > 1 ? argv[1] : "";
  u64 a = argc > 2 ? strtoull(argv[2], 0, 10) : 0, b = argc > 3 ? strtoull(argv[3], 0, 10) : 0;
  if (!strcmp(k, "echo")) { out(argc > 2 ? argv[2] : ""); out("\n"); return 0; }
  if (!strcmp(k, "idle")) { out("ready\n"); for (;;) sleep(1000); }
  if (!strcmp(k, "variant")) { build(a); variant(b, argc > 4 ? strtoull(argv[4], 0, 10) : 0); return 0; } /* cold: rebuild, then change */
  if (!strcmp(k, "warmread")) { /* embedders: build, say ready, then read the variant number from stdin (fork happens in between) */
    build(a); out("ready\n"); char x[32]; ssize_t n = read(0, x, sizeof x - 1); if (n <= 0) return 1; x[n] = 0; variant(strtoull(x, 0, 10), b); return 0; }
  if (!strcmp(k, "warmspin")) { /* in-process embedders: the host forks while we spin, then writes variant+1 into the clone's memory */
    static volatile u64 go; char m[64]; build(a); snprintf(m, sizeof m, "ready %lu\n", (unsigned long)&go); out(m); while (!go) {} variant(go - 1, b); return 0; }
#ifndef __wasi__
  if (!strcmp(k, "warmfile")) { /* checkpointers: build, say ready, wait until the file argv[4] exists; it holds the variant number */
    build(a); out("ready\n"); FILE *f; while (!(f = fopen(argv[4], "r"))) nap(); unsigned long long v = 0; if (fscanf(f, "%llu", &v) != 1) return 1; variant(v, b); return 0; }
  if (!strcmp(k, "serve")) { if (argc > 3) build(b); return serve(argv[2]); }
  if (!strcmp(k, "stream")) { size_t n = 64 << 20; char *p = malloc(n), *q = malloc(n); memset(p, 1, n); out("ready\n"); for (;;) { memcpy(q, p, n); __asm__ volatile("" : : "r"(q) : "memory"); } }
  if (!strcmp(k, "hog")) { out("ready\n"); for (u64 x = 1;; x = x * 3 + 1) KEEP(x); }
#endif
  return run(k, a);
}
