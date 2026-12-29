/* One of everything our kernel keeps in tables, in several processes; then "ready" and a wait for a byte. After it each process uses all
   it has, and what others have. For damaged snapshots: a wrong number must do harm neither when it is read nor when it is used. */
#include "t.h"
#include <linux/filter.h>
#include <linux/seccomp.h>
#include <sys/file.h>
#include <sys/inotify.h>
#include <sys/ipc.h>
#include <sys/mount.h>
#include <sys/msg.h>
#include <sys/prctl.h>
#include <sys/sem.h>
#include <sys/sendfile.h>
#include <sys/utsname.h>
#define FUTEX_WAIT_PRIVATE_ 128
#define FUTEX_WAKE_PRIVATE_ 129
static int fd[80], nf, shm, sem, msg; static char *map[8], big[65536]; static int nm; static timer_t tm; static int word;
static int add(int f) { if (f >= 0 && nf < 80) { fcntl(f, F_SETFL, fcntl(f, F_GETFL) | O_NONBLOCK); fd[nf++] = f; } return f; }
static void *sleeper(void *a) { syscall(SYS_futex, &word, FUTEX_WAIT_PRIVATE_, 0, 0, 0, 0); return 0; }
static void noted(int s) {}
static void cat(const char *n) { int f = open(n, O_RDONLY | O_NONBLOCK); if (f < 0) return; for (int i = 0; i < 40 && read(f, big, sizeof big) > 0; i++) {} lseek(f, 1, 0); read(f, big, 10); close(f); }
static void list(const char *n, int deep) {
    DIR *d = opendir(n); if (!d) return; struct dirent *e; char p[400]; struct stat st;
    while ((e = readdir(d))) { if (e->d_name[0] == '.') continue; snprintf(p, sizeof p, "%s/%s", n, e->d_name); lstat(p, &st); readlink(p, big, 100); if (S_ISREG(st.st_mode)) cat(p); else if (S_ISDIR(st.st_mode) && deep) list(p, deep - 1); }
    closedir(d);
}
static void make(void) {
    int p[2]; char t[] = "/tmp/fXXXXXX"; int f = add(mkstemp(t)); ftruncate(f, 40960); write(f, "abc", 3); flock(f, LOCK_EX);
    struct flock l = {F_WRLCK, SEEK_SET, 5, 7}; fcntl(f, F_SETLK, &l);
    pipe(p); add(p[0]); add(p[1]); write(p[1], big, 5000);
    socketpair(AF_UNIX, SOCK_STREAM, 0, p); add(p[0]); add(p[1]);
    char c[CMSG_SPACE(4)] = {0}; struct iovec io = {"x", 1}; struct msghdr m = {.msg_iov = &io, .msg_iovlen = 1, .msg_control = c, .msg_controllen = sizeof c}; struct cmsghdr *h = CMSG_FIRSTHDR(&m); h->cmsg_level = SOL_SOCKET; h->cmsg_type = SCM_RIGHTS; h->cmsg_len = CMSG_LEN(4); *(int *)CMSG_DATA(h) = f; sendmsg(p[0], &m, 0);
    struct sockaddr_in a = {AF_INET, 0, {htonl(INADDR_LOOPBACK)}}; socklen_t n = sizeof a;
    int s = add(socket(AF_INET, SOCK_STREAM, 0)); bind(s, (void *)&a, n); listen(s, 5); getsockname(s, (void *)&a, &n);
    int k = add(socket(AF_INET, SOCK_STREAM, 0)); connect(k, (void *)&a, n); write(k, "hello", 5); k = add(socket(AF_INET, SOCK_STREAM, 0)); connect(k, (void *)&a, n); add(accept(s, 0, 0));
    int u = add(socket(AF_INET, SOCK_DGRAM, 0)); a.sin_port = 0; bind(u, (void *)&a, n); getsockname(u, (void *)&a, &n); sendto(u, "dgram", 5, 0, (void *)&a, n);
    int e = add(epoll_create1(0)); struct epoll_event ev = {EPOLLIN | EPOLLET, {.fd = 3}}; epoll_ctl(e, EPOLL_CTL_ADD, p[1], &ev); epoll_ctl(e, EPOLL_CTL_ADD, s, &ev); int e2 = add(epoll_create1(0)); epoll_ctl(e2, EPOLL_CTL_ADD, e, &ev);
    add(eventfd(3, 0)); int tf = add(timerfd_create(CLOCK_MONOTONIC, 0)); struct itimerspec ts = {{0, 1000000}, {0, 1000000}}; timerfd_settime(tf, 0, &ts, 0);
    sigset_t ss; sigemptyset(&ss); sigaddset(&ss, SIGUSR2); sigprocmask(SIG_BLOCK, &ss, 0); add(signalfd(-1, &ss, 0)); raise(SIGUSR2); sigqueue(getpid(), SIGUSR2, (union sigval){5});
    int i = add(inotify_init1(0)); inotify_add_watch(i, "/tmp", IN_ALL_EVENTS); close(open("/tmp/seen", O_CREAT | O_RDWR, 0600));
    int pt = add(open("/dev/ptmx", O_RDWR | O_NOCTTY)); int no = 0; ioctl(pt, TIOCSPTLCK, &no); char pn[40]; ioctl(pt, TIOCGPTN, &no); sprintf(pn, "/dev/pts/%d", no); add(open(pn, O_RDWR | O_NOCTTY)); write(pt, "tty\n", 4);
    add(open("/proc/self/status", O_RDONLY)); add(open("/proc/self/oom_score_adj", O_RDWR)); char tn[60]; sprintf(tn, "/proc/self/task/%d/stat", getpid()); add(open(tn, O_RDONLY)); add(open("/proc/self/fdinfo/1", O_RDONLY)); add(open("/proc", O_RDONLY)); add(open("/proc/self/fd", O_RDONLY)); add(open("/proc/self/task", O_RDONLY)); add(open("/proc/self/ns/pid", O_RDONLY)); add(open("/proc/sys/kernel/pid_max", O_RDONLY)); add(open("/proc/net/tcp", O_RDONLY)); add(open("/tmp", O_RDONLY)); add(open("/tmp", O_PATH)); add(open("/dev/null", O_RDWR)); add(open("/dev/urandom", O_RDONLY)); add(memfd_create("m", MFD_ALLOW_SEALING)); add(syscall(SYS_pidfd_open, getppid(), 0));
    map[nm++] = mmap(0, 16384, 3, MAP_PRIVATE, f, 8192); map[nm++] = mmap(0, 16384, 3, MAP_SHARED, f, 4096); map[nm++] = mmap(0, 40960, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0); map[nm++] = mmap(0, 8192, 3, MAP_SHARED | MAP_ANONYMOUS, -1, 0); for (int j = 0; j < nm; j++) map[j][1] = 1; mprotect(map[2] + 4096, 4096, 1);
    shm = shmget(IPC_PRIVATE, 8192, 0600); map[nm++] = shmat(shm, 0, 0); sem = semget(IPC_PRIVATE, 2, 0600); struct sembuf sb = {0, 1, SEM_UNDO}; semop(sem, &sb, 1); msg = msgget(IPC_PRIVATE, 0600); struct { long t; char x[8]; } mb = {1, "msg"}; msgsnd(msg, &mb, 8, IPC_NOWAIT);
    struct sigevent se = {.sigev_notify = SIGEV_SIGNAL, .sigev_signo = SIGUSR1}; signal(SIGUSR1, noted); timer_create(CLOCK_MONOTONIC, &se, &tm); struct itimerspec far = {{0, 0}, {50, 0}}; timer_settime(tm, 0, &far, 0);
    struct itimerval it = {{0, 0}, {40, 0}}; setitimer(ITIMER_REAL, &it, 0); stack_t st = {malloc(20000), 0, 20000}; sigaltstack(&st, 0); prctl(PR_SET_NAME, "every"); prctl(PR_SET_CHILD_SUBREAPER, 1);
    prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0); struct sock_filter fl = {BPF_RET | BPF_K, 0, 0, SECCOMP_RET_ALLOW}; struct sock_fprog pg = {1, &fl}; prctl(PR_SET_SECCOMP, 2, &pg);
    pthread_t th; pthread_attr_t at; pthread_attr_init(&at); pthread_attr_setstacksize(&at, 65536); pthread_create(&th, &at, sleeper, 0); if (!fork()) _exit(3);
}
static void use(void) {
    char p[60], b[600]; struct stat st; alarm(100);
    for (int i = 0; i < nf; i++) {
        int f = fd[i]; struct pollfd q = {f, POLLIN | POLLOUT}; poll(&q, 1, 0); fstat(f, &st); int n; ioctl(f, FIONREAD, &n); struct epoll_event ev[4]; epoll_wait(f, ev, 4, 0);
        sprintf(p, "/proc/self/fdinfo/%d", f); cat(p); sprintf(p, "/proc/self/fd/%d", f); readlink(p, b, 100); fcntl(f, F_GETOWN); fcntl(f, F_GET_SEALS); struct flock l = {F_RDLCK, SEEK_SET, 0, 0}; fcntl(f, F_GETLK, &l);
        struct iovec io = {b, 100}; char c[200]; struct msghdr m = {.msg_iov = &io, .msg_iovlen = 1, .msg_control = c, .msg_controllen = sizeof c}; recvmsg(f, &m, MSG_DONTWAIT); accept4(f, 0, 0, SOCK_NONBLOCK); struct sockaddr_storage sa; socklen_t sl = sizeof sa; getsockname(f, (void *)&sa, &sl); getpeername(f, (void *)&sa, &sl); int v; sl = 4; getsockopt(f, SOL_SOCKET, SO_ERROR, &v, &sl);
        read(f, b, 100); write(f, "7", 1); lseek(f, 1, SEEK_CUR); pread(f, b, 100, 3); pwrite(f, "8", 1, 9); lseek(f, 0, SEEK_SET); read(f, b, 600); syscall(SYS_getdents64, f, b, sizeof b); struct statfs sf; fstatfs(f, &sf); struct termios tt; ioctl(f, TCGETS, &tt); struct itimerspec g; timerfd_gettime(f, &g); int d = dup(f); shutdown(f, 1); close(d);
    }
    cat("/proc/self/maps"); cat("/proc/self/smaps"); 
    for (int i = 0; i < nm; i++) { volatile char *m = map[i]; signal(SIGSEGV, SIG_DFL); mincore((void *)m, 4096, b); msync((void *)m, 4096, MS_SYNC); mprotect((void *)m, 8192, 3); m[1]++; m[4097]++; madvise((void *)(m + 4096), 4096, MADV_DONTNEED); m[4098]++; }
    char *z = sbrk(20000); if (z != (void *)-1) { memset(z, 1, 20000); sbrk(-20000); } z = mmap(0, 1 << 20, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0); if (z != MAP_FAILED) { z[0] = 1; z = mremap(z, 1 << 20, 2 << 20, MREMAP_MAYMOVE); if (z != MAP_FAILED) munmap(z + 4096, 4096); }
    z = mremap(map[0], 16384, 32768, MREMAP_MAYMOVE); if (z != MAP_FAILED) { z[2]++; munmap(z + 4096, 4096); } munmap(map[1] + 4096, 4096); munmap(map[2], 40960);
    struct sembuf sb = {1, 1, IPC_NOWAIT}; semop(sem, &sb, 1); struct { long t; char x[8]; } mb; msgrcv(msg, &mb, 8, 0, IPC_NOWAIT); struct shmid_ds ds; shmctl(shm, IPC_STAT, &ds); shmdt(map[4]); shmctl(shm, IPC_RMID, 0); semctl(sem, 0, IPC_RMID); msgctl(msg, IPC_RMID, 0);
    struct itimerspec g; timer_gettime(tm, &g); timer_getoverrun(tm); timer_delete(tm); struct rusage ru; getrusage(RUSAGE_CHILDREN, &ru); sched_yield(); struct timespec ns = {0, 1000}; nanosleep(&ns, 0); sigset_t ss; sigemptyset(&ss); sigaddset(&ss, SIGUSR2); siginfo_t si; sigtimedwait(&ss, &si, &ns); raise(SIGUSR1);
    for (int i = 0; i < 3; i++) { pid_t k = fork(); if (!k) _exit(0); waitpid(k, 0, 0); } __atomic_store_n(&word, 1, __ATOMIC_SEQ_CST); syscall(SYS_futex, &word, FUTEX_WAKE_PRIVATE_, 9, 0, 0, 0); wait4(-1, 0, WNOHANG, 0);
    getpgid(0); getsid(0); setpgid(0, 0); setsid(); getppid(); uname((void *)b); sethostname("x", 1); chdir("/tmp"); getcwd(b, 100); umask(022); mount("none", "/tmp", "tmpfs", 0, 0); umount("/tmp");
    list("/proc/self", 1); list("/proc", 1); cat("/proc/self/mountinfo"); cat("/proc/locks"); for (int i = 0; i < nf; i++) close(fd[i]);
}
int main(int argc, char **argv) {
    signal(SIGPIPE, SIG_IGN); int go[2]; pipe(go); make(); signal(SIGCHLD, SIG_DFL);
    for (int i = 0; i < 3; i++) if (!fork()) {
        nf = 0; nm = 0; char c; close(go[1]);
        if (i == 1) unshare(CLONE_NEWUTS | CLONE_NEWIPC | CLONE_NEWNET | CLONE_NEWNS | CLONE_NEWCGROUP);
        if (i == 2) { unshare(CLONE_NEWUSER | CLONE_NEWPID); if (fork()) { wait(0); _exit(0); } }
        make(); read(go[0], &c, 1); use(); _exit(0);
    }
    close(go[0]); usleep(3000); puts("ready"); fflush(stdout); char c; read(0, &c, 1); close(go[1]); use(); while (wait(0) > 0) {} puts("used"); return 0;
}
