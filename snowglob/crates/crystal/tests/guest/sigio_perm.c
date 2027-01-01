// Whom SIGIO may reach (sigio_perm): who set the owner with F_SETOWN may signal a process when its effective user is root or
// one of its real and effective users is the real or saved user of that process. It is who set the owner that counts, not
// who writes. Run as root; the answers of Linux are in sigio_perm.txt.
#define _GNU_SOURCE
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <sys/wait.h>
#include <unistd.h>

static volatile int told;
static void on_io(int s) {
    (void)s;
    told++;
}
static int cmd[2], ans[2];

// B, of user 2000, counts what reaches it and says how many when asked.
static pid_t b(void) {
    pid_t p = fork();
    if (p == 0) {
        struct sigaction sa = {0};
        sa.sa_handler = on_io;
        sa.sa_flags = SA_RESTART;
        sigaction(SIGIO, &sa, 0);
        setresuid(2000, 2000, 2000);
        char c;
        write(ans[1], "r", 1);
        while (read(cmd[0], &c, 1) == 1 && c == 'q') {
            int n = told;
            told = 0;
            write(ans[1], &n, sizeof n);
        }
        _exit(0);
    }
    char c;
    read(ans[0], &c, 1);
    return p;
}
static int asked(void) {
    int n;
    write(cmd[1], "q", 1);
    read(ans[0], &n, sizeof n);
    return n;
}

// In a child of the given users: set the owner of the pipe to B and turn signal-driven I/O on, or write to it, or both.
static void as(uid_t r, uid_t e, uid_t s, int own, int wr, int *p, pid_t to) {
    pid_t k = fork();
    if (k == 0) {
        setresuid(r, e, s);
        if (own) {
            fcntl(p[0], F_SETOWN, to);
            fcntl(p[0], F_SETFL, O_ASYNC);
        }
        if (wr)
            write(p[1], "x", 1);
        _exit(0);
    }
    waitpid(k, 0, 0);
}

int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    pipe(cmd);
    pipe(ans);
    pid_t to = b();
    struct {
        const char *what;
        uid_t r, e, s;
    } who[] = {
        {"another user", 1000, 1000, 1000},
        {"effective user is B's", 1000, 2000, 1000},
        {"real user is B's", 2000, 1000, 1000},
        {"saved user is B's", 1000, 1000, 2000},
        {"root", 0, 0, 0},
        {"real user root", 0, 1000, 1000},
    };
    for (unsigned i = 0; i < sizeof who / sizeof *who; i++) {
        int p[2];
        pipe(p);
        as(who[i].r, who[i].e, who[i].s, 1, 1, p, to);
        printf("owner set and written by %s: B told %d\n", who[i].what, asked());
        close(p[0]);
        close(p[1]);
    }
    // Root sets the owner, another user writes: B is told. The other way round, it isn't.
    int p[2];
    pipe(p);
    fcntl(p[0], F_SETOWN, to);
    fcntl(p[0], F_SETFL, O_ASYNC);
    as(1000, 1000, 1000, 0, 1, p, to);
    printf("owner set by root, written by another user: B told %d\n", asked());
    as(1000, 1000, 1000, 1, 0, p, to);
    write(p[1], "x", 1);
    printf("owner set by another user, written by root: B told %d\n", asked());
    write(cmd[1], "x", 1);
    waitpid(to, 0, 0);
    return 0;
}
