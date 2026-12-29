/* One way per argument to use up a machine. Prints the error that stopped it. */
#include "t.h"
#include <pthread.h>
#include <sys/epoll.h>
#include <sys/eventfd.h>
#include <sys/file.h>
#include <sys/ipc.h>
#include <sys/msg.h>
#include <sys/resource.h>
#include <sys/sem.h>
#include <sys/shm.h>
#include <sys/un.h>
#include <sys/xattr.h>
static void done(const char *what, long n) { char b[99]; int e = errno; sprintf(b, "%s after %ld: %s\n", what, n, n < 0 ? "-" : strerrorname_np(e) ?: "0"); write(1, b, strlen(b)); }
static void files(void) { struct rlimit r = {65536, 65536}; setrlimit(RLIMIT_NOFILE, &r); }
/* Run f in as many processes as there can be, all alive until the first is done. */
static int procs(void (*f)(void)) { int n = 0, p[2]; pipe(p); for (;;) { pid_t k = fork(); if (!k) { close(p[1]); f(); char c; read(p[0], &c, 1); _exit(0); } if (k < 0) break; n++; } return n; }
static void vmas(void) { for (long i = 0; i < 70000; i++) if (mmap(0, 4096, i & 1 ? 1 : 3, MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE, -1, 0) == MAP_FAILED) { done("mmap", i); break; } }
static void sparse(void) { char *p = mmap(0, 1L << 37, 3, MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE, -1, 0); if (p == MAP_FAILED) { done("sparse", 0); return; } for (long i = 0; i < 1L << 37; i += 1 << 21) p[i] = 1; }
static void pipes(void) { files(); static char b[65536]; long n = 0; int p[2]; while (!pipe2(p, O_NONBLOCK)) { while (write(p[1], b, sizeof b) > 0) {} n++; } done("pipe", n); }
static void socks(void) { files(); static char b[65536]; long n = 0; int p[2]; while (!socketpair(AF_UNIX, SOCK_STREAM | SOCK_NONBLOCK, 0, p)) { while (write(p[1], b, sizeof b) > 0) {} while (write(p[0], b, sizeof b) > 0) {} n++; } done("socketpair", n); }
static void dgrams(void) { files(); static char b[4]; long n = 0; int p[2]; while (!socketpair(AF_UNIX, SOCK_DGRAM | SOCK_NONBLOCK, 0, p)) { while (write(p[1], b, 1) > 0) {} n++; } done("dgram", n); }
static void rights(void) { /* descriptors in flight, inside sockets that are in flight */
    long n = 0; int in = open("/dev/null", 0);
    for (;; n++) { int p[2]; if (socketpair(AF_UNIX, SOCK_STREAM | SOCK_NONBLOCK, 0, p)) break;
        char c = 0, u[CMSG_SPACE(4 * 253)]; struct iovec io = {&c, 1}; struct msghdr m = {.msg_iov = &io, .msg_iovlen = 1, .msg_control = u, .msg_controllen = sizeof u};
        struct cmsghdr *h = CMSG_FIRSTHDR(&m); h->cmsg_level = SOL_SOCKET; h->cmsg_type = SCM_RIGHTS; h->cmsg_len = CMSG_LEN(4 * 253); for (int i = 0; i < 253; i++) ((int *)CMSG_DATA(h))[i] = in;
        while (sendmsg(p[0], &m, 0) > 0) {} close(p[0]); close(in); in = p[1]; }
    done("rights", n);
}
static void inodes(void) { long n = 0; char b[300]; memset(b, 'x', 300); mkdir("/tmp/d", 0700); chdir("/tmp/d"); for (;; n++) { sprintf(b + 240, "%ld", n); int f = open(b, O_CREAT | O_WRONLY, 0600); if (f < 0) break; close(f); } done("create", n); }
static void links(void) { long n = 0; char b[300]; memset(b, 'x', 300); mkdir("/tmp/d", 0700); chdir("/tmp/d"); close(open("a", O_CREAT, 0600)); for (;; n++) { sprintf(b + 240, "%ld", n); if (link("a", b)) break; } done("link", n); }
static void symlinks(void) { long n = 0; static char t[4096], b[99]; memset(t, 'x', 2000); chdir("/tmp"); for (;; n++) { sprintf(b, "%ld", n); if (symlink(t, b)) break; } done("symlink", n); }
static void deep(void) { long n = 0; chdir("/tmp"); for (; n < 300000; n++) if (mkdir("d", 0700) || chdir("d")) break; done("mkdir", n); }
static void epolls(void) { files(); static int e[8000], f[8000]; int ne = 0, nf = 0; long n = 0; while (ne < 2000 && (e[ne] = epoll_create1(0)) >= 0) ne++; while (nf < 8000 && (f[nf] = eventfd(0, 0)) >= 0) nf++;
    for (int i = 0; i < ne; i++) for (int j = 0; j < nf; j++) { struct epoll_event v = {EPOLLIN}; if (epoll_ctl(e[i], EPOLL_CTL_ADD, f[j], &v)) { done("epoll_ctl", n); return; } n++; } done("epolls", -n); }
/* what is watched is closed before the sets that watch it, each by the end of the process */
static void watched(void) { files(); static int f[8000]; int nf = 0, e; long n = 0; while (nf < 8000 && (f[nf] = eventfd(0, 0)) >= 0) nf++;
    for (int i = 0; i < 8 && (e = epoll_create1(0)) >= 0; i++) for (int j = 0; j < nf; j++) { struct epoll_event v = {EPOLLIN}; if (epoll_ctl(e, EPOLL_CTL_ADD, f[j], &v)) { done("epoll_ctl", n); return; } n++; } done("watched", -n); }
/* the same with one call: a range of descriptors, or a socket with all of them in its queue; again and again */
static int f8[8000]; static int watch(void) { files(); int nf = 0, e; while (nf < 8000 && (f8[nf] = eventfd(0, 0)) >= 0) nf++;
    for (int i = 0; i < 8 && (e = epoll_create1(0)) >= 0; i++) for (int j = 0; j < nf; j++) { struct epoll_event v = {EPOLLIN}; if (epoll_ctl(e, EPOLL_CTL_ADD, f8[j], &v)) break; } return nf; }
static void ranged(void) { int nf = watch(); done("ranged", syscall(SYS_close_range, f8[0], f8[nf - 1], 0) ? -1 : -(long)nf); }
static void queued(void) { int nf = watch(), s[2], n = 0, z = 1 << 20; socketpair(AF_UNIX, SOCK_DGRAM, 0, s); setsockopt(s[0], SOL_SOCKET, SO_SNDBUF, &z, sizeof z);
    for (int i = 0; i + 250 <= nf; i += 250) { static char c[CMSG_SPACE(1000)]; struct iovec v = {"x", 1}; struct msghdr m = {.msg_iov = &v, .msg_iovlen = 1, .msg_control = c, .msg_controllen = sizeof c};
        struct cmsghdr *h = CMSG_FIRSTHDR(&m); h->cmsg_level = SOL_SOCKET; h->cmsg_type = SCM_RIGHTS; h->cmsg_len = CMSG_LEN(1000); memcpy(CMSG_DATA(h), f8 + i, 1000);
        if (sendmsg(s[0], &m, MSG_DONTWAIT) != 1) break; for (int k = 0; k < 250; k++) close(f8[i + k]); n++; }
    close(s[0]); close(s[1]); done("queued", -n); }
static void sems(void) { long n = 0; while (semget(IPC_PRIVATE, 30000, 0600) >= 0) n++; done("semget", n); }
static void msgs(void) { static struct { long t; char b[8192]; } m = {1}; long n = 0; for (int q; (q = msgget(IPC_PRIVATE, 0600)) >= 0; n++) while (!msgsnd(q, &m, n & 1 ? 0 : 8192, IPC_NOWAIT)) {} done("msgget", n); }
static void shms(void) { long n = 0; int i; while ((i = shmget(IPC_PRIVATE, 1 << 20, 0600)) >= 0) { char *p = shmat(i, 0, 0); if (p == (void *)-1) break; memset(p, 1, 1 << 20); shmdt(p); n++; } done("shm", n); }
static void locks(void) { int f = open("/tmp/l", O_CREAT | O_RDWR, 0600); long n = 0; for (;; n++) { struct flock l = {.l_type = F_WRLCK, .l_start = n * 2, .l_len = 1}; if (fcntl(f, F_SETLK, &l)) break; } done("lock", n); }
static void sigs(void) { sigset_t s; sigfillset(&s); sigprocmask(SIG_BLOCK, &s, 0); long n = 0; while (!sigqueue(getpid(), SIGRTMIN, (union sigval){0})) n++; done("sigqueue", n); }
static void timers(void) { long n = 0; timer_t t; struct sigevent e = {.sigev_notify = SIGEV_NONE}; while (!timer_create(CLOCK_MONOTONIC, &e, &t)) n++; done("timer_create", n); }
/* all of them expire all the time */
static void ticks(void) { timer_t t; struct sigevent e = {.sigev_notify = SIGEV_NONE}; struct itimerspec i = {{0, 1}, {0, 1}}; for (long n = 0; n < 1024 && !timer_create(CLOCK_MONOTONIC, &e, &t); n++) timer_settime(t, 0, &i, 0); for (;;) getppid(); }
/* pages that are touched, given back and touched again; the same in a file and in children */
static void churn(void) { long z = 32 << 20; char *p = mmap(0, z, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0); for (;;) { for (long i = 0; i < z; i += 4096) p[i] = 1; madvise(p, z, MADV_DONTNEED); } }
/* the same, one page in each 2 MiB, so that every page needs a table of its own */
static void schurn(void) { long z = 8L << 30; char *p = mmap(0, z, 3, MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE, -1, 0); for (;;) { for (long i = 0; i < z; i += 1 << 21) p[i] = 1; madvise(p, z, MADV_DONTNEED); } }
static void fchurn(void) { long z = 32 << 20; int f = open("/tmp/c", O_CREAT | O_RDWR, 0600); ftruncate(f, z); char *p = mmap(0, z, 3, MAP_SHARED, f, 0); for (;;) { for (long i = 0; i < z; i += 4096) p[i] = 1; ftruncate(f, 0); ftruncate(f, z); } }
static void pchurn(void) { long z = 16 << 20; char *p = mmap(0, z, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0); memset(p, 1, z); for (;;) { pid_t k = fork(); if (!k) { for (long i = 0; i < z; i += 4096) p[i] = 2; _exit(0); } waitpid(k, 0, 0); } }
static void fcopy(void) { static char b[1 << 20]; int f = open("/tmp/b", O_CREAT | O_RDWR, 0600), g = open("/tmp/g", O_CREAT | O_RDWR, 0600); write(f, b, sizeof b); for (;;) { loff_t i = 0, o = 0; copy_file_range(f, &i, g, &o, sizeof b, 0); } }
/* every lookup of an address passes all of them */
static void names(void) { files(); struct sockaddr_in a = {AF_INET}, b = {AF_INET, htons(9), {htonl(0x7f000001)}}; a.sin_addr = b.sin_addr; int s = socket(AF_INET, SOCK_DGRAM, 0); for (;;) { int f = socket(AF_INET, SOCK_DGRAM, 0); if (f < 0 || bind(f, (void *)&a, sizeof a)) break; } for (;;) { sendto(s, "x", 1, 0, (void *)&b, sizeof b); connect(s, (void *)&b, sizeof b); } }
static void *idle(void *a) { pause(); return 0; }
static void threads(void) { pthread_attr_t a; pthread_attr_init(&a); pthread_attr_setstacksize(&a, 65536); long n = 0; pthread_t t; int e; while (!(e = pthread_create(&t, &a, idle, 0))) n++; errno = e; done("pthread_create", n); }
static void args(void) { char *v[70] = {"/t", "sleep"}, *s = malloc(100001); memset(s, 'x', 100000); s[100000] = 0; for (int i = 2; i < 20; i++) v[i] = s; v[20] = 0; execve("/t", v, 0); }
static void backlog(void) { files(); int l = socket(AF_UNIX, SOCK_STREAM, 0); struct sockaddr_un a = {AF_UNIX, "/tmp/s"}; bind(l, (void *)&a, sizeof a); listen(l, 1 << 30); long n = 0; for (;; n++) { int c = socket(AF_UNIX, SOCK_STREAM | SOCK_NONBLOCK, 0); if (c < 0 || connect(c, (void *)&a, sizeof a)) break; close(c); } done("connect", n); }
static void ptys(void) { files(); long n = 0; static char b[4096]; for (int f; (f = open("/dev/ptmx", O_RDWR | O_NONBLOCK)) >= 0; n++) write(f, b, 4096); done("ptmx", n); }
static void file(void) { static char b[65536]; memset(b, 'y', sizeof b); int f = open("/tmp/y", O_CREAT | O_WRONLY, 0600); long n = 0, k; while ((k = write(f, b, sizeof b)) > 0) n += k; done("write", n >> 20); close(f); unlink("/tmp/y"); f = open("/tmp/z", O_CREAT | O_WRONLY, 0600); done("again", write(f, b, 5) == 5 ? -1 : 0); }
static void memfd(void) { static char b[65536]; long n = 0; int f = syscall(SYS_memfd_create, "m", 0); while (write(f, b, sizeof b) > 0) n++; done("memfd", n * 65536 >> 20); }
static void alloc(void) { errno = 0; char *p = mmap(0, 1L << 36, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0); done("64 GiB", p == MAP_FAILED ? 0 : -1); long n = 0; while ((p = malloc(1 << 20))) { memset(p, 1, 1 << 20); n++; } done("malloc", n); }
static void child(void (*f)(void)) { pid_t k = fork(); if (!k) { f(); _exit(0); } int s; waitpid(k, &s, 0); printf("child %s %d\n", WIFSIGNALED(s) ? "killed by" : "exit", WIFSIGNALED(s) ? WTERMSIG(s) : WEXITSTATUS(s)); fflush(stdout); }
static void forkbomb(void) { for (;;) if (fork() < 0) { static int k; if (++k > 50) { _exit(errno != EAGAIN); } } }
static void flips(void) { unsigned *c = mmap(0, 4096, 7, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0); for (long i = 0;; i++) { c[0] = 0xc3; c[8] = i; __builtin___clear_cache((char *)c, (char *)c + 4); ((void (*)(void))c)(); } }
static void futexes(void) { static int w; for (long i = 0;; i++) syscall(SYS_futex, &w, 1, 1, 0, 0, 0); }
static void remaps(void) { char *p = mmap(0, 512 << 20, 3, MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE, -1, 0); for (long i = 0;; i++) { mprotect(p, 512 << 20, i & 1 ? 1 : 3); madvise(p, 512 << 20, MADV_DONTNEED); } }
static void bigio(void) { static char b[1 << 20]; int f = open("/tmp/b", O_CREAT | O_RDWR, 0600); write(f, b, sizeof b); for (;;) pread(f, b, sizeof b, 0); }
static void lsproc(void) { char b[65536]; for (;;) { int f = open("/proc/self/maps", 0); while (read(f, b, sizeof b) > 0) {} close(f); } }
static struct { char *n; void (*f)(void); int all; } T[] = {
#define X(n) {#n, n, 0}
#define A(n) {#n "*", n, 1}
    X(vmas), A(vmas), X(sparse), A(sparse), X(pipes), A(pipes), X(socks), A(socks), X(dgrams), X(rights), X(inodes), X(links), X(symlinks), X(deep), X(epolls), A(epolls), X(watched), A(watched), X(ranged), X(queued), X(sems), X(msgs), X(shms), X(locks), A(locks), X(sigs), A(sigs), X(timers), A(timers), X(threads), A(args), X(backlog), X(ptys), X(file), X(memfd), X(alloc), X(forkbomb), X(flips), X(futexes), X(remaps), X(bigio), X(ticks), A(ticks), X(churn), X(schurn), X(fchurn), X(pchurn), X(fcopy), X(names), X(lsproc)};
int main(int c, char **v) {
    if (c == 1) { for (int i = 0; i < sizeof T / sizeof *T; i++) puts(T[i].n); return 0; }
    if (!strcmp(v[1], "sleep")) { pause(); return 0; }
    for (int i = 0; i < sizeof T / sizeof *T; i++) if (!strcmp(T[i].n, v[1])) {
        if (T[i].all) { int n = procs(T[i].f); done("fork", n); sleep(1); } else child(T[i].f);
        done("over", -1); return 0;
    }
    return 9;
}
