// Sets in sets, against this host's Linux: a chain of the full depth gets ready, and the ways from a file up to the sets that
// nobody holds are limited by their length (500, 100, 50, 10), which keeps what a wake-up has to walk small.
#define _GNU_SOURCE
#include <errno.h>
#include <poll.h>
#include <stdio.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/wait.h>
#include <unistd.h>

static struct epoll_event ev = {.events = EPOLLIN}, out;

static const char *add(int set, int fd) {
    return epoll_ctl(set, EPOLL_CTL_ADD, fd, &ev) ? strerrorname_np(errno) : "ok";
}

// A chain of n sets, a pipe with a byte (or one that comes later) in the last: is the first ready?
static void deep(int n, int late) {
    int s[6], p[2];
    const char *bad = "ok", *r;
    if (pipe(p)) return;
    for (int i = 0; i < n; i++) s[i] = epoll_create1(0);
    if (strcmp(r = add(s[n - 1], p[0]), "ok")) bad = r;
    for (int i = n - 1; i > 0; i--)
        if (strcmp(r = add(s[i - 1], s[i]), "ok")) bad = r;
    pid_t c = 0;
    if (!late) { if (write(p[1], "x", 1) != 1) return; }
    else if (!(c = fork())) { usleep(100000); _exit(write(p[1], "x", 1) != 1); }
    int w = epoll_wait(s[0], &out, 1, late ? 1500 : 0);
    struct pollfd f = {.fd = s[0], .events = POLLIN};
    int q = poll(&f, 1, 0);
    printf("sets %d late %d: ctl %s wait %d poll %d\n", n, late, bad, w, q);
    fflush(stdout);
    if (c) waitpid(c, 0, 0);
    for (int i = 0; i < n; i++) close(s[i]);
    close(p[0]);
    close(p[1]);
}

// Up to `n` duplicates of `fd` into `set`: how many went in, and what stopped it.
static void fill(const char *what, int set, int fd, int n) {
    int ok = 0, err = 0, d = -1;
    while (ok < n) {
        d = dup(fd);
        if (d < 0 || epoll_ctl(set, EPOLL_CTL_ADD, d, &ev)) { err = errno; break; }
        ok++;
    }
    // What was refused is not in the set.
    const char *left = err && epoll_ctl(set, EPOLL_CTL_DEL, d, 0) ? strerrorname_np(errno) : "-";
    printf("%s: %d, then %s, del %s\n", what, ok, err ? strerrorname_np(err) : "ok", left);
    fflush(stdout);
}

// The file comes after the sets are nested: `above` sets over the one it goes into, the first of them holding it `times`.
static void after(int above, int times, int n) {
    if (fork()) { wait(0); return; }
    int p[2], s[5];
    char what[64];
    if (pipe(p)) _exit(1);
    for (int i = 0; i <= above; i++) s[i] = epoll_create1(0);
    for (int i = 1; i <= above; i++)
        for (int j = 0; j < (i == 1 ? times : 1); j++) add(s[i], dup(s[i - 1]));
    snprintf(what, sizeof what, "file under %d sets held %d times", above, times);
    fill(what, s[0], p[0], n);
    _exit(0);
}

// The set comes after the file: refused when the ways would be too many, and at once when there are too many already.
static void before(int n) {
    if (fork()) { wait(0); return; }
    int p[2], in = epoll_create1(0), up = epoll_create1(0);
    if (pipe(p)) _exit(1);
    fill("flat", in, p[0], n);
    printf("then nest %d: %s\n", n, add(up, in));
    fflush(stdout);
    _exit(0);
}

// Five sets in a chain, each held k times by the one before; an empty pipe in the last.
static void wide(int k) {
    if (fork()) { wait(0); return; }
    int p[2], s[5];
    if (pipe(p)) _exit(1);
    for (int i = 0; i < 5; i++) s[i] = epoll_create1(0);
    printf("wide %d pipe: %s\n", k, add(s[4], p[0]));
    for (int i = 3; i >= 0; i--) fill("wide link", s[i], s[i + 1], k);
    printf("wide wait %d\n", epoll_wait(s[0], &out, 1, 10));
    fflush(stdout);
    _exit(0);
}

int main(void) {
    for (int n = 1; n <= 6; n++)
        for (int late = 0; late < 2; late++) deep(n, late);
    after(0, 1, 600);
    after(1, 1, 600);
    after(1, 5, 600);
    after(2, 1, 600);
    after(3, 1, 600);
    after(4, 1, 600);
    before(500);
    before(501);
    wide(24);
}
