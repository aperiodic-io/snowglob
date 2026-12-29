// A machine that holds one of everything our kernel keeps: for snapshots that are damaged on purpose (`pk damage`).
// Says "ready" once all of it is there, then uses it for as long as it is left alone. What a call answers doesn't matter:
// in a damaged machine anything may be gone. That our kernel gets through is what is tested.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <linux/filter.h>
#include <linux/futex.h>
#include <poll.h>
#include <pthread.h>
#include <sched.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/eventfd.h>
#include <sys/file.h>
#include <sys/inotify.h>
#include <sys/ipc.h>
#include <sys/mman.h>
#include <sys/mount.h>
#include <sys/msg.h>
#include <sys/prctl.h>
#include <sys/ptrace.h>
#include <sys/sem.h>
#include <sys/shm.h>
#include <sys/signalfd.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/time.h>
#include <sys/timerfd.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <linux/netlink.h>
#include <linux/rtnetlink.h>
#include <netinet/in.h>
#include <unistd.h>

static int up[2], *word;
static void nothing(int s) { (void)s; }
static void here(void) { (void)!write(up[1], "x", 1); }
#define KID(...) do { if (!fork()) { here(); for (int i = 0; i < 100000; i++) { __VA_ARGS__; usleep(300); } _exit(0); } kids++; } while (0)
static void *waits(void *a) {
    for (;;) syscall(SYS_futex, word + 1, FUTEX_WAIT, word[1], 0, 0, 0), sched_yield();
    return a;
}
// Two programs under a tracer: one stops at each call, makes children and threads that are traced too; the other stopped by itself, and is let go now and then.
static void *ends(void *a) { return a; }
static void traces(void) {
    int st, own = fork();
    if (!own) for (ptrace(PTRACE_TRACEME, 0, 0, 0);;) raise(SIGSTOP), usleep(100);
    int two = fork();
    if (!two) for (unsigned i = 0;; i++) {
        pthread_t t;
        getppid(), usleep(200);
        if (i % 9 == 0 && !fork()) _exit(4);
        if (i % 9 == 4) pthread_create(&t, 0, ends, 0), pthread_join(t, 0);
        waitpid(-1, 0, WNOHANG);
    }
    waitpid(own, &st, WUNTRACED);
    ptrace(PTRACE_SEIZE, two, 0, PTRACE_O_TRACESYSGOOD | PTRACE_O_TRACEFORK | PTRACE_O_TRACECLONE | PTRACE_O_TRACEEXIT), ptrace(PTRACE_INTERRUPT, two, 0, 0);
    here();
    for (unsigned i = 0;; i++) {
        char regs[512];
        int p = waitpid(-1, &st, __WALL | WNOHANG);
        if (p > 0 && WIFSTOPPED(st)) ptrace(PTRACE_GETREGS, p, 0, regs), ptrace(PTRACE_PEEKDATA, p, &word, 0), ptrace(p == own ? PTRACE_CONT : PTRACE_SYSCALL, p, 0, i % 50 ? 0 : SIGUSR1);
        else usleep(300);
        if (i % 97 == 0) kill(two, SIGSTOP), kill(two, SIGCONT);
    }
}
int main(int argc, char **argv) {
    if (argc > 1) return 0;
    int kids = 0;
    char b[8192] = {1};
    signal(SIGUSR1, nothing), signal(SIGALRM, nothing), signal(SIGPIPE, SIG_IGN);
    if (pipe(up)) return 1;
    word = mmap(0, 1 << 16, 3, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
    // Files: a deleted one, a sparse one, one mapped twice, one that is sealed, a lock, a watch.
    int gone = open("/tmp/gone", O_RDWR | O_CREAT, 0600), hole = open("/tmp/hole", O_RDWR | O_CREAT, 0600), lock = open("/tmp/lock", O_RDWR | O_CREAT, 0600);
    unlink("/tmp/gone"), (void)!write(gone, b, sizeof b), (void)!pwrite(hole, b, 100, 1 << 20);
    symlink("/tmp/hole", "/tmp/link"), link("/tmp/hole", "/tmp/second"), mkdir("/tmp/dir", 0700), mkfifo("/tmp/fifo", 0600);
    char *map = mmap(0, 1 << 20, 3, MAP_SHARED, hole, 0), *priv = mmap(0, 1 << 20, 3, MAP_PRIVATE, hole, 0);
    int mem = memfd_create("m", MFD_ALLOW_SEALING);
    ftruncate(mem, 8192), fcntl(mem, F_ADD_SEALS, F_SEAL_SHRINK);
    int ino = inotify_init1(IN_NONBLOCK), dir = open("/tmp/dir", O_RDONLY | O_DIRECTORY);
    inotify_add_watch(ino, "/tmp/dir", IN_ALL_EVENTS);
    // Pipes and sockets with bytes, datagrams and descriptors on their way.
    int p[2], q[2], u[2], d[2], in = socket(AF_INET, SOCK_STREAM, 0), udp = socket(AF_INET, SOCK_DGRAM, 0), un = socket(AF_UNIX, SOCK_STREAM, 0);
    pipe2(p, O_NONBLOCK), pipe(q), socketpair(AF_UNIX, SOCK_STREAM | SOCK_NONBLOCK, 0, u), socketpair(AF_UNIX, SOCK_DGRAM | SOCK_NONBLOCK, 0, d);
    (void)!write(p[1], b, 5000), (void)!write(d[1], b, 10), (void)!write(d[1], b, 20);
    char c[CMSG_SPACE(8)] = {0};
    struct iovec io = {b, 1};
    struct msghdr m = {.msg_iov = &io, .msg_iovlen = 1, .msg_control = c, .msg_controllen = sizeof c};
    *CMSG_FIRSTHDR(&m) = (struct cmsghdr){.cmsg_len = CMSG_LEN(8), .cmsg_level = SOL_SOCKET, .cmsg_type = SCM_RIGHTS};
    memcpy(CMSG_DATA(CMSG_FIRSTHDR(&m)), (int[]){gone, d[0]}, 8), sendmsg(u[1], &m, 0);
    struct sockaddr_in a = {.sin_family = AF_INET, .sin_port = htons(7000), .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
    struct sockaddr_un ua = {.sun_family = AF_UNIX, .sun_path = "/tmp/sock"};
    bind(in, (void *)&a, sizeof a), listen(in, 8), bind(udp, (void *)&a, sizeof a), bind(un, (void *)&ua, sizeof ua), listen(un, 8);
    int con = socket(AF_INET, SOCK_STREAM, 0), con2 = socket(AF_INET, SOCK_STREAM, 0);
    connect(con, (void *)&a, sizeof a), (void)!write(con, b, 3000), connect(con2, (void *)&a, sizeof a);
    int acc = accept4(in, 0, 0, SOCK_NONBLOCK);
    fcntl(in, F_SETFL, O_NONBLOCK), fcntl(udp, F_SETFL, O_NONBLOCK), sendto(udp, b, 99, 0, (void *)&a, sizeof a);
    // Datagrams: half put together, for a group, for two on one port, an error that waits; and netlink with an answer and groups.
    struct sockaddr_in g = {.sin_family = AF_INET, .sin_port = htons(7001), .sin_addr.s_addr = htonl(0xef010203)}, none = a;
    none.sin_port = htons(7009);
    int one = 1, half = socket(AF_INET, SOCK_DGRAM | SOCK_NONBLOCK, 0), many[2], nl = socket(AF_NETLINK, SOCK_RAW | SOCK_NONBLOCK, NETLINK_ROUTE);
    sendto(half, b, 700, MSG_MORE, (void *)&a, sizeof a);
    for (int i = 0; i < 2; i++) {
        many[i] = socket(AF_INET, SOCK_DGRAM | SOCK_NONBLOCK, 0), setsockopt(many[i], SOL_SOCKET, SO_REUSEPORT, &one, 4), setsockopt(many[i], SOL_SOCKET, SO_TIMESTAMP, &one, 4), setsockopt(many[i], IPPROTO_IP, IP_PKTINFO, &one, 4);
        bind(many[i], (void *)&(struct sockaddr_in){.sin_family = AF_INET, .sin_port = htons(7001)}, sizeof g);
        setsockopt(many[i], IPPROTO_IP, IP_ADD_MEMBERSHIP, &(struct ip_mreq){{htonl(0xef010203)}, {htonl(INADDR_LOOPBACK)}}, sizeof(struct ip_mreq));
    }
    setsockopt(half, IPPROTO_IP, IP_MULTICAST_IF, &a.sin_addr, 4), setsockopt(many[0], IPPROTO_IP, IP_RECVERR, &one, 4);
    sendto(many[0], b, 60, 0, (void *)&g, sizeof g), sendto(many[0], b, 40, 0, (void *)&none, sizeof none);
    struct { struct nlmsghdr h; struct ifinfomsg i; } ask = {{sizeof ask, RTM_GETLINK, NLM_F_REQUEST | NLM_F_DUMP, 1, 0}, {AF_UNSPEC}};
    bind(nl, (void *)&(struct sockaddr_nl){AF_NETLINK, 0, 0, RTMGRP_LINK | RTMGRP_IPV4_IFADDR}, sizeof(struct sockaddr_nl)), send(nl, &ask, sizeof ask, 0);
    // Things to wait for.
    int ev = eventfd(3, EFD_NONBLOCK), tfd = timerfd_create(CLOCK_MONOTONIC, TFD_NONBLOCK), ep = epoll_create1(0), ep2 = epoll_create1(0);
    struct itimerspec it = {{0, 700000}, {0, 700000}};
    timerfd_settime(tfd, 0, &it, 0);
    sigset_t set;
    sigemptyset(&set), sigaddset(&set, SIGUSR2), sigprocmask(SIG_BLOCK, &set, 0);
    int sfd = signalfd(-1, &set, SFD_NONBLOCK);
    int fds[] = {p[0], u[0], d[0], in, udp, un, acc, ev, tfd, sfd, ino, ep2};
    for (int i = 0; i < 12; i++) epoll_ctl(ep, EPOLL_CTL_ADD, fds[i], &(struct epoll_event){EPOLLIN | (i % 3 ? 0 : EPOLLET), {.u32 = i}});
    kill(getpid(), SIGUSR2);
    // System V: memory, semaphores, messages.
    int shm = shmget(IPC_PRIVATE, 20000, 0600 | IPC_CREAT), sem = semget(5, 3, 0600 | IPC_CREAT), msg = msgget(6, 0600 | IPC_CREAT);
    char *at = shmat(shm, 0, 0);
    struct { long t; char d[100]; } mb = {4};
    for (int i = 0; i < 5; i++) mb.t = 1 + i, msgsnd(msg, &mb, 10 * i, IPC_NOWAIT);
    // Processes that wait in every way there is, in groups, sessions and namespaces of their own.
    KID((void)!read(q[0], b, 1));
    KID(semop(sem, &(struct sembuf){1, -1, SEM_UNDO}, 1));
    KID(msgrcv(msg, &mb, 100, 77, 0));
    KID(int l = open("/tmp/lock", O_RDWR); flock(l, LOCK_EX), usleep(500), close(l));
    KID(epoll_wait(ep, (struct epoll_event[8]){}, 8, 1));
    KID(struct pollfd pf[2] = {{p[0], POLLIN}, {udp, POLLOUT}}; poll(pf, 2, 1));
    KID(syscall(SYS_futex, word, FUTEX_WAIT, word[0], &(struct timespec){0, 900000}, 0, 0));
    KID((void)!open("/tmp/fifo", O_RDONLY));
    KID(setsid(); setpgid(0, 0); int k = fork(); if (!k) _exit(3); if (i % 2) waitpid(k, 0, 0));
    KID(if (!i) unshare(CLONE_NEWUSER | CLONE_NEWNS | CLONE_NEWUTS | CLONE_NEWIPC | CLONE_NEWNET | CLONE_NEWPID), sethostname("x", 1); mount("t", "/tmp/dir", "tmpfs", 0, 0); if (!fork()) _exit(0); umount("/tmp/dir"));
    KID(sigsuspend(&(sigset_t){}); kill(getppid(), SIGUSR1));
    KID(char *n = mmap(0, 1 << 16, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0); n[5000] = 1; mprotect(n, 4096, 1); munmap(n + 4096, 4096); mremap(n, 4096, 1 << 14, MREMAP_MAYMOVE));
    if (!fork()) traces();
    kids++;
    // One with filters on its calls: a load, jumps, arithmetic, its own memory.
    struct sock_filter f[] = {{0x20, 0, 0, 0}, {0x02, 0, 0, 3}, {0x54, 0, 0, 0xfff}, {0x60, 0, 0, 3}, {0x15, 0, 1, 39}, {6, 0, 0, 0x50001}, {0x05, 0, 0, 1}, {6, 0, 0, 0}, {6, 0, 0, 0x7fff0000}};
    KID(if (i < 3) prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0), prctl(PR_SET_SECCOMP, 2, &(struct sock_fprog){9, f}); syscall(SYS_getpid); getppid());
    if (!fork()) _exit(7);  // stays a zombie
    pthread_t t;
    for (int i = 0; i < 3; i++) pthread_create(&t, 0, waits, 0);
    flock(lock, LOCK_SH | LOCK_NB), fcntl(hole, F_SETLK, &(struct flock){F_WRLCK, SEEK_SET, 10, 10});
    setitimer(ITIMER_REAL, &(struct itimerval){{0, 900}, {0, 900}}, 0);
    for (int i = 0; i < kids; i++) while (read(up[0], b, 1) < 0 && errno == EINTR);
    (void)!write(1, "ready\n", 6);
    for (unsigned i = 0;; i++) {
        word[0]++, word[1]++, syscall(SYS_futex, word, FUTEX_WAKE, 99, 0, 0, 0), syscall(SYS_futex, word + 1, FUTEX_WAKE, 99, 0, 0, 0);
        struct epoll_event e[8];
        for (int k = 0, n = epoll_wait(ep, e, 8, 1); k < n; k++) (void)!read(fds[e[k].data.u32 % 12], b, sizeof b);
        m.msg_controllen = sizeof c, sendmsg(u[1], &m, 0);
        struct msghdr r = {.msg_iov = &io, .msg_iovlen = 1, .msg_control = c, .msg_controllen = sizeof c};
        if (recvmsg(u[0], &r, 0) > 0 && r.msg_controllen >= CMSG_LEN(4)) close(*(int *)CMSG_DATA(CMSG_FIRSTHDR(&r)));
        (void)!write(p[1], b, 100), (void)!write(ev, &(long){1}, 8), (void)!write(q[1], b, 1), sendto(udp, b, 9, 0, (void *)&a, sizeof a), (void)!write(con, b, 50);
        semop(sem, &(struct sembuf){1, 1, IPC_NOWAIT}, 1), mb.t = 1 + i % 80, msgsnd(msg, &mb, 9, IPC_NOWAIT), msgrcv(msg, &mb, 100, 0, IPC_NOWAIT);
        for (int k = 0; k < 2; k++) (void)!recv(many[k], b, 100, 0), recv(many[k], b, 100, MSG_ERRQUEUE);
        sendto(half, b, 9, i % 3 ? MSG_MORE : 0, (void *)&a, sizeof a), sendto(many[1], b, 60, 0, (void *)&g, sizeof g), sendto(many[0], b, 40, 0, (void *)&none, sizeof none);
        (void)!recv(nl, b, sizeof b, 0), send(nl, &ask, sizeof ask, 0);
        int f = openat(dir, "new", O_CREAT | O_RDWR, 0600);
        (void)!write(f, b, 5000), rename("/tmp/dir/new", "/tmp/dir/old"), unlink("/tmp/dir/old"), close(f);
        map[i % 256 * 4096]++, priv[i % 256 * 4096]++, at[i % 5 * 4096]++, (void)!pread(gone, b, 8192, 0);
        kill(0, SIGUSR1), waitpid(-1, 0, WNOHANG);
        if (i % 7 == 0) if (!fork()) execl("/usr/local/bin/holds", "holds", "end", (char *)0), _exit(0);
        close(con2), con2 = socket(AF_INET, SOCK_STREAM | SOCK_NONBLOCK, 0), connect(con2, (void *)&a, sizeof a), close(accept(in, 0, 0));
    }
}
