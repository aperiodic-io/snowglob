/* A thread asleep in every kind of call that waits for something; then what each waits for comes, and it says how its call ended. */
#include "t.h"
#include <mqueue.h>
#include <sys/file.h>
#include <sys/inotify.h>
#include <sys/msg.h>
#include <sys/sem.h>
#include <sys/sendfile.h>

static char big[1 << 17];
static int empty[2], full[2], none[2], go[2], many, most, timer, sigs, listener, crowded, files, quiet[2], stuffed[2], grams[2], deaf, late, ino, ptm, pts, kid, pidfd,
    sem, in, out, outer, old;
static mqd_t mqr, mqw;
static struct sockaddr_un at = {AF_UNIX, "l"}, at2 = {AF_UNIX, "c"}, at3 = {AF_UNIX, "d"};
struct msg { long type; char text[8192]; };

static long rd(int f) { char b[8]; return read(f, b, sizeof b); }
static long pipe_read(void) { return rd(empty[0]); }
static long pipe_write(void) { return write(full[1], big, 5000); }
static long pipe_splice(void) { return splice(empty[0], 0, none[1], 0, 1, 0); }
static long pipe_tee(void) { return tee(empty[0], none[1], 1, 0) >= 0; }
static long pipe_sendfile(void) { off_t o = 0; return sendfile(full[1], files, &o, 100); }
static long event_read(void) { return rd(many); }
static long event_write(void) { unsigned long v = 5; return write(most, &v, 8); }
static long timer_read(void) { return rd(timer); }
static long signal_read(void) { struct signalfd_siginfo s; return read(sigs, &s, sizeof s) == sizeof s ? s.ssi_signo - SIGRTMIN : -1; }
static long signal_wait(void) { sigset_t s; sigemptyset(&s); sigaddset(&s, SIGRTMIN + 2); return sigwaitinfo(&s, 0) - SIGRTMIN; }
static long sock_accept(void) { return accept(listener, 0, 0) >= 0; }
static long sock_recv(void) { char b[8]; return recv(quiet[0], b, 8, 0); }
static long sock_recvmmsg(void) { char b[8]; struct iovec v = {b, 8}; struct mmsghdr h = {{.msg_iov = &v, .msg_iovlen = 1}}; return recvmmsg(quiet[0], &h, 1, 0, 0); }
static long sock_send(void) { return send(stuffed[0], big, 1000, 0); }
static long sock_sendfile(void) { off_t o = 0; return sendfile(stuffed[0], files, &o, 100); }
static long sock_gram(void) { return send(grams[0], "x", 1, 0); }
static long sock_grams(void) { struct iovec v = {"yz", 2}; struct mmsghdr h[2] = {{{.msg_iov = &v, .msg_iovlen = 1}}, {{.msg_iov = &v, .msg_iovlen = 1}}}; return sendmmsg(grams[0], h, 2, 0); }
static long sock_crowd(void) { return sendto(late, "x", 1, 0, (void *)&at3, sizeof at3); }
static long sock_connect(void) { return connect(socket(AF_UNIX, SOCK_STREAM, 0), (void *)&at2, sizeof at2); }
static long lock_flock(void) { return flock(open("f", O_RDWR), LOCK_EX); }
static long lock_range(void) { struct flock l = {F_WRLCK, SEEK_SET, 0, 1}; return fcntl(open("f", O_RDWR), F_OFD_SETLKW, &l); }
static long fifo_open(void) { return open("fifo", O_RDONLY) >= 0; }
static long sem_zero(void) { struct sembuf s = {0, 0, 0}; return semop(sem, &s, 1); }
static long sem_take(void) { struct sembuf s = {1, -1, 0}; struct timespec t = {50, 0}; return semtimedop(sem, &s, 1, &t); }
static long msg_take(void) { struct msg m; return msgrcv(in, &m, 100, 0, 0); }
static long msg_give(void) { struct msg *m = calloc(1, sizeof *m); m->type = 1; return msgsnd(out, m, 100, 0); }
static long mq_take(void) { char b[16]; return mq_receive(mqr, b, 16, 0); }
static long mq_give(void) { return mq_send(mqw, "b", 1, 0); }
static long see_poll(void) { struct pollfd p[] = {{none[1], POLLERR}, {quiet[0], POLLPRI}, {pidfd, POLLIN}, {mqr, POLLPRI}, {stuffed[0], POLLPRI}}; return poll(p, 5, -1); }
static long see_select(void) { fd_set s; FD_ZERO(&s); FD_SET(go[0], &s); return select(go[0] + 1, &s, 0, 0, 0); }
static long see_epoll(void) { struct epoll_event e; return epoll_wait(outer, &e, 1, 50000); }
static long notes_read(void) { char b[400]; return read(ino, b, sizeof b) > 0; }
static long tty_read(void) { return rd(pts); }
static long tty_write(void) { return write(pts, big, sizeof big); }
static long wait_child(void) { int s; return waitpid(kid, &s, 0) == kid ? WEXITSTATUS(s) : -1; }
static long wait_vfork(void) { int p = vfork(); if (!p) { char b; syscall(SYS_read, go[0], &b, 1); _exit(0); } return p > 0; }
static long sleep_some(void) { return usleep(120000); }
static pthread_mutex_t mutex = PTHREAD_MUTEX_INITIALIZER;
static long futex_wait(void) { return pthread_mutex_lock(&mutex) || pthread_mutex_unlock(&mutex); }

static struct asleep { const char *name; long (*f)(void); long r; int e; pthread_t t; } all[] = {
#define W(f) {#f, f}
    W(pipe_read), W(pipe_write), W(pipe_splice), W(pipe_tee), W(pipe_sendfile), W(event_read), W(event_write), W(timer_read), W(signal_read),
    W(signal_wait), W(sock_accept), W(sock_recv), W(sock_recvmmsg), W(sock_send), W(sock_sendfile), W(sock_gram), W(sock_grams), W(sock_crowd), W(sock_connect),
    W(lock_flock), W(lock_range), W(fifo_open), W(sem_zero), W(sem_take), W(msg_take), W(msg_give), W(mq_take), W(mq_give), W(see_poll),
    W(see_select), W(see_epoll), W(notes_read), W(tty_read), W(tty_write), W(wait_child), W(wait_vfork), W(sleep_some), W(futex_wait),
};
static void *run(void *a) { struct asleep *w = a; errno = 0; w->r = w->f(); w->e = w->r < 0 ? errno : 0; return 0; }
static void fill(int f) { int fl = fcntl(f, F_GETFL); fcntl(f, F_SETFL, fl | O_NONBLOCK); while (write(f, big, 4096) > 0) {} while (write(f, big, 1) > 0) {} fcntl(f, F_SETFL, fl); }
/* Takes what comes, until nothing does for a while. */
static void drain(int f) { struct pollfd p = {f, POLLIN}; while (poll(&p, 1, 100) > 0 && read(f, big, sizeof big) > 0) {} }

int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    alarm(60);
    mkdir("/tmp", 01777);
    /* Several of these run at a time on the host. */
    char dir[] = "/tmp/asleepXXXXXX", took[40], gave[40]; assert(mkdtemp(dir) && !chdir(dir));
    sprintf(took, "/asleep_r%d", getpid()); sprintf(gave, "/asleep_w%d", getpid());
    sigset_t s; sigemptyset(&s); sigaddset(&s, SIGRTMIN + 2); sigaddset(&s, SIGRTMIN + 1); sigprocmask(SIG_BLOCK, &s, 0);
    sigdelset(&s, SIGRTMIN + 2); sigs = signalfd(-1, &s, 0);
    assert(!pipe(empty) && !pipe(full) && !pipe(none) && !pipe(go));
    if (!(kid = fork())) { char b; close(go[1]); read(go[0], &b, 1); _exit(7); }
    pidfd = syscall(SYS_pidfd_open, kid, 0);
    files = open("f", O_CREAT | O_RDWR, 0600); write(files, big, 4096); flock(files, LOCK_EX);
    struct flock l = {F_WRLCK, SEEK_SET, 0, 1}; assert(fcntl(files, F_OFD_SETLK, &l) == 0);
    fill(full[1]);
    many = eventfd(0, 0); most = eventfd(0, 0); unsigned long v = -2; write(most, &v, 8);
    timer = timerfd_create(CLOCK_MONOTONIC, 0);
    listener = socket(AF_UNIX, SOCK_STREAM, 0); assert(!bind(listener, (void *)&at, sizeof at) && !listen(listener, 5));
    /* One is in the queue of this one already, and there is room for no other. */
    crowded = socket(AF_UNIX, SOCK_STREAM, 0); assert(!bind(crowded, (void *)&at2, sizeof at2) && !listen(crowded, 0));
    assert(!connect(socket(AF_UNIX, SOCK_STREAM, 0), (void *)&at2, sizeof at2));
    socketpair(AF_UNIX, SOCK_STREAM, 0, quiet); socketpair(AF_UNIX, SOCK_STREAM, 0, stuffed); fill(stuffed[0]);
    socketpair(AF_UNIX, SOCK_DGRAM, 0, grams); while (send(grams[0], "a", 1, MSG_DONTWAIT) == 1) {}
    deaf = socket(AF_UNIX, SOCK_DGRAM, 0); assert(!bind(deaf, (void *)&at3, sizeof at3)); late = socket(AF_UNIX, SOCK_DGRAM, 0);
    while (sendto(late, "a", 1, MSG_DONTWAIT, (void *)&at3, sizeof at3) == 1) {}
    mkfifo("fifo", 0600); close(open("noted", O_CREAT | O_RDWR, 0600));
    sem = semget(IPC_PRIVATE, 2, 0600); semctl(sem, 0, SETVAL, 1);
    in = msgget(IPC_PRIVATE, 0600); out = msgget(IPC_PRIVATE, 0600);
    struct msg *m = calloc(1, sizeof *m); m->type = 3; while (msgsnd(out, m, 8192, IPC_NOWAIT) == 0) {}
    struct mq_attr ma = {0, 1, 16}; mq_unlink(took); mq_unlink(gave);
    mqr = mq_open(took, O_CREAT | O_RDWR, 0600, &ma); mqw = mq_open(gave, O_CREAT | O_RDWR, 0600, &ma); mq_send(mqw, "a", 1, 0);
    ino = inotify_init(); inotify_add_watch(ino, ".", IN_DELETE);
    ptm = posix_openpt(O_RDWR | O_NOCTTY); grantpt(ptm); unlockpt(ptm); pts = open(ptsname(ptm), O_RDWR | O_NOCTTY);
    struct termios tt; tcgetattr(pts, &tt); cfmakeraw(&tt); tcsetattr(pts, TCSANOW, &tt);
    outer = epoll_create1(0); int inner = epoll_create1(0); struct epoll_event e = {EPOLLIN};
    epoll_ctl(inner, EPOLL_CTL_ADD, go[0], &e); epoll_ctl(outer, EPOLL_CTL_ADD, inner, &e);
    pthread_mutex_lock(&mutex);

    int n = sizeof all / sizeof *all;
    pthread_attr_t pa; pthread_attr_init(&pa); pthread_attr_setstacksize(&pa, 1 << 16);
    for (int i = 0; i < n; i++) { assert(!pthread_create(&all[i].t, &pa, run, all + i)); }
    usleep(60000);
    printf("asleep: %d take, %d wait for zero\n", semctl(sem, 1, GETNCNT), semctl(sem, 0, GETZCNT));
    usleep(20000);

    write(empty[1], "abcdefghijklmnopqrst", 20); write(none[1], "", 0);
    /* read takes at most 8 of it, splice 1, tee none. */
    drain(full[0]);
    v = 1; write(many, &v, 8); rd(most);
    struct itimerspec ts = {{0, 0}, {0, 1}}; timerfd_settime(timer, 0, &ts, 0);
    kill(getpid(), SIGRTMIN + 1); kill(getpid(), SIGRTMIN + 2);
    connect(socket(AF_UNIX, SOCK_STREAM, 0), (void *)&at, sizeof at); accept(crowded, 0, 0);
    write(quiet[1], "12345678", 8); usleep(1000); write(quiet[1], "12345678", 8);
    drain(stuffed[1]); drain(grams[1]); drain(deaf);
    flock(files, LOCK_UN); l.l_type = F_UNLCK; fcntl(files, F_OFD_SETLK, &l);
    open("fifo", O_WRONLY);
    semctl(sem, 0, SETVAL, 0); semctl(sem, 1, SETVAL, 1);
    m->type = 9; msgsnd(in, m, 5, 0); msgrcv(out, m, 8192, 0, 0);
    char b[16]; mq_send(mqr, "abc", 3, 0); mq_receive(mqw, b, 16, 0);
    unlink("noted");
    write(ptm, "x", 1); drain(ptm);
    pthread_mutex_unlock(&mutex);
    /* For the child, the vfork child, select and epoll. */
    write(go[1], "gogo", 4); close(go[1]);
    for (int i = 0; i < n; i++) { pthread_join(all[i].t, 0); printf("%s: %ld %s\n", all[i].name, all[i].r, all[i].e ? strerrorname_np(all[i].e) : ""); }
    semctl(sem, 0, IPC_RMID); msgctl(in, IPC_RMID, 0); msgctl(out, IPC_RMID, 0); mq_unlink(took); mq_unlink(gave);
    unlink("l"); unlink("c"); unlink("d"); unlink("f"); unlink("fifo"); rmdir(dir);
    puts("end");
    return 0;
}
