#include "t.h"
#include <mqueue.h>
#include <grp.h>
#include <sys/prctl.h>
#define RAWOPEN(n,f,m,a) syscall(SYS_mq_open,n,f,m,a)
static char big[8192];
static mqd_t mk(const char *n, int fl, int mode, long max, long size) {
    struct mq_attr a = {.mq_maxmsg = max, .mq_msgsize = size};
    return mq_open(n, fl | O_CREAT, mode, &a);
}
static struct timespec in(long ms) {
    struct timespec t; clock_gettime(CLOCK_REALTIME, &t);
    t.tv_nsec += ms * 1000000; t.tv_sec += t.tv_nsec / 1000000000; t.tv_nsec %= 1000000000; return t;
}
static volatile int hits; static volatile int code, val;
static void on(int s, siginfo_t *i, void *u) { hits++; code = i->si_code; val = i->si_int; }
static void none(int s) {}
#define KID(...) do { fflush(stdout); pid_t _p = fork(); if (!_p) { alarm(5); __VA_ARGS__; fflush(stdout); _exit(0); } int _s; waitpid(_p, &_s, 0); printf("kid: %s %d\n", WIFSIGNALED(_s) ? "signal" : "exit", WIFSIGNALED(_s) ? WTERMSIG(_s) : WEXITSTATUS(_s)); } while (0)
static void nobody(void) { setgroups(0, 0); setresgid(1000, 1000, 1000); setresuid(1000, 1000, 1000); }
int main(void) {
    const char *names[] = {"/a","/b","/c","/d","/e","/f","/g","/h","/i","/j","/k","/l"};
    for (int i = 0; i < 12; i++) mq_unlink(names[i]);
    struct sigaction sa = {.sa_sigaction = on, .sa_flags = SA_SIGINFO}; sigaction(SIGUSR1, &sa, 0);
    unsigned pr;
    puts("== timeouts");
    mqd_t a = mk("/a", O_RDWR, 0600, 1, 16);
    struct timespec t = in(50);
    P(mq_timedreceive(a, big, 16, &pr, &t));
    P(mq_send(a, "x", 1, 1));
    t = in(50); P(mq_timedsend(a, "x", 1, 1, &t));
    puts("== access mode");
    mqd_t r = mq_open("/a", O_RDONLY | O_NONBLOCK), w = mq_open("/a", O_WRONLY | O_NONBLOCK);
    P(mq_receive(w, big, 16, &pr));
    P(mq_receive(r, big, 16, &pr));
    P(mq_send(r, "x", 1, 1));
    puts("== priority");
    P(mq_send(w, "x", 1, 32768));
    P(mq_send(w, "x", 1, 32767));
    puts("== cloexec");
    P(fcntl(a, F_GETFD));
    P(fcntl(a, F_GETFL));
    puts("== umask and mode");
    umask(022);
    mqd_t b = mk("/b", O_RDWR, 0666, 2, 16);
    struct stat st; P(fstat(b, &st)); printf("mode %o size %ld\n", st.st_mode, (long)st.st_size);
    KID(nobody(); P(mq_open("/b", O_WRONLY)); P(mq_open("/b", O_RDONLY)); P(mq_unlink("/b")); P(syscall(SYS_mq_unlink, "b")));
    KID(nobody(); mqd_t q = mk("/c", O_RDWR | O_NONBLOCK, 0, 2, 16); P(q >= 0); P(mq_send(q, "x", 1, 0)); P(mq_open("/c", O_RDWR)));
    puts("== an open descriptor after the rights are gone");
    mqd_t p = mk("/d", O_RDWR | O_NONBLOCK, 0600, 2, 16);
    KID(nobody(); P(mq_send(p, "x", 1, 0)));
    puts("== limits");
    KID(nobody(); struct rlimit l; getrlimit(RLIMIT_MSGQUEUE, &l); printf("limit %ld\n", (long)l.rlim_cur); l.rlim_cur = l.rlim_max = 1000; P(setrlimit(RLIMIT_MSGQUEUE, &l)); P(mk("/e", O_RDWR, 0600, 10, 8192)));
    KID(nobody(); int n = 0; char s[16]; while (n < 40) { sprintf(s, "/lim%d", n); if (mk(s, O_RDWR, 0600, 10, 8192) < 0) break; n++; } printf("queues of a user: %d %s\n", n, strerrorname_np(errno)); for (int i = 0; i < n; i++) { sprintf(s, "/lim%d", i); mq_unlink(s); });
    P(mk("/e", O_RDWR, 0600, 65537, 16) >= 0);
    P(mk("/f", O_RDWR, 0600, 10, 16777217) >= 0);
    puts("== notify");
    struct sigevent ev = {.sigev_notify = SIGEV_SIGNAL, .sigev_signo = SIGUSR1, .sigev_value.sival_int = 77};
    mqd_t g = mk("/g", O_RDWR | O_NONBLOCK, 0600, 4, 16);
    P(mq_notify(g, &ev)); P(mq_notify(g, &ev));
    KID(P(mq_notify(g, &ev)); P(mq_notify(g, 0)));
    P(mq_send(g, "x", 1, 0)); printf("hits %d code %d val %d\n", hits, code, val);
    P(mq_receive(g, big, 16, &pr));
    P(mq_notify(g, &ev));
    hits = 0; P(mq_notify(g, 0));
    P(mq_receive(g, big, 16, &pr));
    P(mq_notify(g, &ev)); hits = 0;
    { fflush(stdout); pid_t k = fork(); if (!k) { alarm(5); fcntl(g, F_SETFL, 0); _exit(mq_receive(g, big, 16, &pr)); }
      usleep(300000); P(mq_send(g, "y", 1, 0)); int s; waitpid(k, &s, 0); printf("a waiting receiver got %d, hits %d\n", WEXITSTATUS(s), hits); fcntl(g, F_SETFL, O_NONBLOCK); mq_receive(g, big, 16, &pr); }
    mq_notify(g, 0);
    puts("notify, close another descriptor of it"); mqd_t g2 = mq_open("/g", O_RDWR);
    P(mq_notify(g, &ev)); hits = 0; P(mq_close(g2));
    KID(P(mq_notify(g, &ev))); 
    P(mq_send(g, "x", 1, 0)); printf("hits %d\n", hits); mq_receive(g, big, 16, &pr); mq_notify(g, 0);
    puts("a process that ended keeps none");
    KID(P(mq_notify(g, &ev)));
    P(mq_notify(g, &ev)); mq_notify(g, 0);
    struct sigevent no = {.sigev_notify = SIGEV_NONE};
    P(mq_notify(g, &no)); KID(P(mq_notify(g, &ev))); mq_notify(g, 0);
    struct sigevent th = {.sigev_notify = 4, .sigev_signo = SIGUSR1}; ((int *)&th)[4] = gettid();
    P(syscall(SYS_mq_notify, g, &th)); mq_notify(g, 0);
    puts("== bad buffers");
    mqd_t h = mk("/h", O_RDWR, 0600, 1, 16); mq_send(h, "x", 1, 0);
    { fflush(stdout); pid_t k = fork(); if (!k) { alarm(3); _exit(mq_send(h, "z", 1, 0) ? 9 : 0); }
      usleep(300000); P(syscall(SYS_mq_timedreceive, h, 8, 16, 0, 0)); int s; waitpid(k, &s, 0); printf("sender: %s\n", WIFSIGNALED(s) ? "never woken" : "sent"); }
    puts("== signals");
    { struct sigaction x = {.sa_handler = none}; sigaction(SIGALRM, &x, 0); mqd_t i = mk("/i", O_RDWR, 0600, 1, 16);
      ualarm(100000, 0); P(mq_receive(i, big, 16, &pr)); signal(SIGALRM, SIG_DFL); }
    puts("== names and flags");
    P(RAWOPEN("/j", O_CREAT | O_RDWR, 0600, 0) >= 0); P(RAWOPEN("", O_CREAT | O_RDWR, 0600, 0)); P(RAWOPEN(".", O_CREAT | O_RDWR, 0600, 0) >= 0);
    P(RAWOPEN("k", O_CREAT | 3, 0600, 0) >= 0); P(RAWOPEN("l", O_CREAT | O_RDWR | O_TRUNC, 0600, 0) >= 0);
    puts("== read");
    lseek(b, 0, 0); P(read(b, big, 100) > 0);
    for (int i = 0; i < 12; i++) mq_unlink(names[i]);
    mq_unlink("/."); 
    return 0;
}
