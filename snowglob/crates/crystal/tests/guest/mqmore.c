// More of what Linux does with message queues: names, access modes, the descriptor as a file, and who is told of a message.
#include "t.h"
#include <mqueue.h>
#include <grp.h>
#define RAWOPEN(n, f) syscall(SYS_mq_open, n, f, 0600, 0)
#define KID(...) do { fflush(stdout); pid_t _p = fork(); if (!_p) { alarm(5); __VA_ARGS__; fflush(stdout); _exit(0); } int _s; waitpid(_p, &_s, 0); printf("kid: %s %d\n", WIFSIGNALED(_s) ? "signal" : "exit", WIFSIGNALED(_s) ? WTERMSIG(_s) : WEXITSTATUS(_s)); } while (0)
static volatile int hits;
static void on(int s, siginfo_t *i, void *u) { hits++; }
static void nobody(void) { if (setgroups(0, 0) || setresgid(1000, 1000, 1000) || setresuid(1000, 1000, 1000)) _exit(9); }
static mqd_t mk(const char *n, int fl, int mode, long max) {
    struct mq_attr a = {.mq_maxmsg = max, .mq_msgsize = 16};
    mq_unlink(n);
    return mq_open(n, fl | O_CREAT, mode, &a);
}
int main(int c, char **v) {
    struct sigaction sa = {.sa_sigaction = on, .sa_flags = SA_SIGINFO | SA_RESTART}; sigaction(SIGUSR1, &sa, 0);
    char buf[64] = ""; unsigned pr;
    if (c > 1) {
        // Another program in the process that asked to be told.
        mqd_t q = atoi(v[1]);
        P(mq_send(q, "x", 1, 0)); printf("hits %d\n", hits);
        struct sigevent no = {.sigev_notify = SIGEV_NONE};
        KID(P(mq_notify(q, &no)));
        return 0;
    }
    struct sigevent ev = {.sigev_notify = SIGEV_SIGNAL, .sigev_signo = SIGUSR1};
    puts("== names");
    char longest[300]; memset(longest, 'a', 299); longest[256] = 0;
    P(RAWOPEN("a/b", O_CREAT)); P(RAWOPEN("..", O_CREAT)); P(RAWOPEN(longest, O_CREAT));
    P(syscall(SYS_mq_unlink, "")); P(syscall(SYS_mq_unlink, "a/b")); P(syscall(SYS_mq_unlink, "mq_none"));
    puts("== access mode 3");
    mqd_t q = mk("/m_a", 3, 0600, 2);
    P(q >= 0); P(mq_send(q, "x", 1, 0)); P(mq_receive(q, buf, 16, &pr)); P(mq_open("/m_a", 3));
    mq_unlink("/m_a");
    puts("== order and sizes");
    q = mk("/m_b", O_RDWR | O_NONBLOCK, 0600, 4);
    mq_send(q, "a", 2, 1); mq_send(q, "b", 2, 5); mq_send(q, "c", 2, 3); mq_send(q, "d", 2, 5);
    for (int i = 0; i < 4; i++) { mq_receive(q, buf, 16, &pr); printf("%s %u\n", buf, pr); }
    P(mq_send(q, buf, (size_t)-1, 0));
    P(mq_send(q, buf, 1, 0));
    P(mq_receive(q, buf, (size_t)-1, &pr));
    mq_send(q, "y", 2, 0);
    P(syscall(SYS_mq_timedreceive, q, buf, 16, 8, 0));
    P(mq_receive(q, buf, 16, &pr));
    struct timespec past = {1, 0}, bad = {1, 2000000000};
    for (int i = 0; i < 4; i++) mq_send(q, "z", 1, 0);
    P(mq_timedsend(q, "z", 1, 0, &past)); P(mq_timedsend(q, "z", 1, 0, &bad));
    struct mq_attr wrong = {.mq_flags = 1}, old;
    P(mq_setattr(999, &wrong, &old)); P(mq_getattr(999, &old));
    puts("== as a file");
    char line[128] = "", path[64], to[128] = "";
    P(read(q, line, 100)); fputs(line, stdout);
    P(read(q, line, 100)); P(lseek(q, 0, SEEK_CUR)); P(lseek(q, 0, SEEK_END));
    P(pread(q, line, 6, 0));
    P(write(q, "x", 1));
    struct stat st; fstat(q, &st); printf("mode %o size %ld nlink %ld\n", st.st_mode, (long)st.st_size, (long)st.st_nlink);
    mqd_t w = mq_open("/m_b", O_WRONLY);
    P(read(w, line, 100));
    sprintf(path, "/proc/self/fd/%d", q);
    P(readlink(path, to, 127)); puts(to);
    int again = open(path, O_RDONLY);
    P(again >= 0); P(close(again)); P(mq_getattr(q, &old)); printf("curmsgs %ld\n", old.mq_curmsgs);
    P(fchmod(q, 0640)); fstat(w, &st); printf("mode %o\n", st.st_mode);
    mq_unlink("/m_b");
    fstat(q, &st); printf("nlink %ld\n", (long)st.st_nlink);
    memset(to, 0, sizeof to); P(readlink(path, to, 127)); puts(to);
    again = open(path, O_RDONLY);
    P(again >= 0); close(again);
    for (int i = 0; i < 4; i++) P(mq_receive(q, buf, 16, &pr));
    mq_close(q); mq_close(w);
    puts("== notify");
    umask(0);
    q = mk("/m_c", O_RDWR | O_NONBLOCK, 0622, 4);
    w = mq_open("/m_c", O_WRONLY);
    struct sigevent high = {.sigev_notify = SIGEV_SIGNAL, .sigev_signo = 65};
    P(mq_notify(999, &high)); P(mq_notify(999, &ev));
    P(mq_notify(w, &ev));
    // Whoever may send is heard, though it may not signal the process.
    hits = 0; KID(nobody(); P(mq_send(mq_open("/m_c", O_WRONLY), "x", 1, 0)));
    while (!hits) usleep(1000);
    printf("hits %d\n", hits); mq_receive(q, buf, 16, &pr);
    memset(line, 0, sizeof line); P(mq_notify(q, &ev)); P(read(q, line, 100)); printf("%.40s\n", line);
    KID(P(mq_close(q)); P(mq_notify(w, &ev)));
    P(dup2(0, w) >= 0); KID(P(mq_notify(q, &ev)));
    P(mq_notify(q, &ev));
    puts("== a sender that had to wait");
    mqd_t h = mk("/m_d", O_RDWR, 0600, 1);
    mq_send(h, "1", 1, 0);
    fflush(stdout);
    pid_t k = fork();
    if (!k) { alarm(5); _exit(mq_send(h, "2", 1, 0) != 0); }
    usleep(300000);
    P(mq_notify(h, &ev)); hits = 0;
    P(mq_receive(h, buf, 16, &pr));
    int s; waitpid(k, &s, 0); printf("sent %d, hits %d\n", !WEXITSTATUS(s), hits);
    mq_unlink("/m_c"); mq_unlink("/m_d");
    puts("== exec");
    q = mk("/m_e", O_RDWR | O_NONBLOCK, 0600, 4);
    mq_unlink("/m_e");
    fflush(stdout);
    k = fork();
    if (!k) {
        P(fcntl(q, F_SETFD, 0)); P(mq_notify(q, &ev));
        char n[16]; sprintf(n, "%d", q); fflush(stdout);
        execl("/proc/self/exe", "t", n, NULL); _exit(8);
    }
    waitpid(k, &s, 0); printf("exit %d\n", WEXITSTATUS(s));
    return 0;
}
