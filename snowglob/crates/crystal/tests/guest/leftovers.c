// What a call leaves behind: the time not waited, who is at the other end, and when a file last changed.
#define _GNU_SOURCE
#include <fcntl.h>
#include <stdlib.h>
#include <errno.h>
#include <sys/auxv.h>
#include <sys/resource.h>
#include <termios.h>
#include <poll.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/inotify.h>
#include <sys/mman.h>
#include <sys/select.h>
#include <sys/sendfile.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <unistd.h>
static long newer(struct stat *a, struct stat *b) { return b->st_mtim.tv_sec > a->st_mtim.tv_sec || (b->st_mtim.tv_sec == a->st_mtim.tv_sec && b->st_mtim.tv_nsec > a->st_mtim.tv_nsec); }
int main(void) {
    struct timespec ts = {0, 20000000};
    long r = syscall(SYS_ppoll, 0, 0, &ts, 0, 8);
    printf("ppoll %ld leaves %ld.%09ld\n", r, ts.tv_sec, ts.tv_nsec);
    struct timeval tv = {0, 20000};
    r = syscall(SYS_select, 0, 0, 0, 0, &tv);
    printf("select %ld leaves %ld.%06ld\n", r, tv.tv_sec, tv.tv_usec);
    struct timespec ps = {0, 20000000};
    r = syscall(SYS_pselect6, 0, 0, 0, 0, &ps, 0);
    printf("pselect %ld leaves %ld.%09ld\n", r, ps.tv_sec, ps.tv_nsec);
    int p[2];
    pipe(p), write(p[1], "x", 1);
    struct pollfd f = {p[0], POLLIN, 0};
    ts = (struct timespec){10, 0};
    r = syscall(SYS_ppoll, &f, 1, &ts, 0, 8);
    printf("ready at once %ld leaves %d\n", r, ts.tv_sec >= 9);

    struct sockaddr_un a = {.sun_family = AF_UNIX};
    strcpy(a.sun_path + 1, "leftovers");
    int l = socket(AF_UNIX, SOCK_STREAM, 0), c = socket(AF_UNIX, SOCK_STREAM, 0);
    bind(l, (void *)&a, sizeof a), listen(l, 1), connect(c, (void *)&a, sizeof a);
    struct ucred u;
    socklen_t n = sizeof u;
    getsockopt(c, SOL_SOCKET, SO_PEERCRED, &u, &n);
    printf("not yet accepted: the listener %d %d\n", u.pid == getpid(), u.uid == getuid());

    n = sizeof u;
    getsockopt(l, SOL_SOCKET, SO_PEERCRED, &u, &n);
    printf("a listener's own: %d %d\n", u.pid == getpid(), u.uid == getuid());

    char line[256], path_of[64];
    for (int i = 0; i < 2; i++) {
        FILE *net = fopen(i ? "/proc/net/udp" : "/proc/net/tcp", "r");
        printf("header %zu of %s", fgets(line, sizeof line, net) ? strlen(line) : 0, line);
        fclose(net);
    }

    int m = posix_openpt(O_RDWR | O_NOCTTY);
    grantpt(m), unlockpt(m);
    int sl = open(ptsname(m), O_RDWR | O_NOCTTY);
    struct termios tio;
    tcgetattr(sl, &tio);
    tio.c_oflag = OPOST | OCRNL;
    tcsetattr(sl, TCSANOW, &tio);
    write(sl, "a\rb", 3);
    char out[8] = {0};
    usleep(20000);
    r = read(m, out, sizeof out);
    printf("OCRNL: %ld, a return is a new line %d\n", r, out[1] == '\n');

    unsigned long aux[2];
    FILE *av = fopen("/proc/self/auxv", "r");
    int same = 0, all = 0;
    while (fread(aux, sizeof aux, 1, av) == 1 && aux[0])
        if (aux[0] == AT_PAGESZ || aux[0] == AT_ENTRY || aux[0] == AT_PLATFORM || aux[0] == AT_RANDOM || aux[0] == AT_EXECFN)
            all++, same += aux[1] == getauxval(aux[0]);
    printf("auxv: what the program was given at its start: %d of %d\n", same, all);
    fclose(av);

    printf("O_DIRECT on a directory: %d %d\n", open("/tmp", O_RDONLY | O_DIRECT), errno);
    int w = inotify_init1(0);
    r = inotify_add_watch(w, "/tmp", IN_OPEN | 0x1000);
    printf("a watch with a bit that means nothing: %ld %d\n", r, errno);

    fflush(stdout);
    signal(SIGCHLD, SIG_IGN);
    if (fork() == 0) {
        for (volatile long i = 0; i < 30000000; i++);
        _exit(0);
    }
    r = wait(0);
    struct rusage ru;
    getrusage(RUSAGE_CHILDREN, &ru);
    printf("a child nobody waits for: %ld, counted %d\n", r, ru.ru_utime.tv_sec || ru.ru_utime.tv_usec || ru.ru_stime.tv_sec || ru.ru_stime.tv_usec);
    signal(SIGCHLD, SIG_DFL);

    void *map = mmap(0, 4096, PROT_READ, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    char where[32];
    sprintf(where, "%08lx-", (long)map);
    FILE *maps = fopen("/proc/self/maps", "r");
    while (fgets(line, sizeof line, maps))
        if (strstr(line, where) == line) printf("a mapping of nothing: [%s]\n", strchr(line, ' ') ? strtok(strchr(line, ' '), "\n") : "");
    fclose(maps);

    fflush(stdout);
    int child = fork();
    if (!child) _exit(0);
    usleep(20000);
    char path[64];
    sprintf(path, "/proc/%d/cmdline", child);
    FILE *cl = fopen(path, "r");
    printf("a zombie's command line: %zu\n", fread(line, 1, sizeof line, cl));
    fclose(cl), waitpid(child, 0, 0);

    for (int close_on_exec = 0; close_on_exec < 2; close_on_exec++) {
        int d = open("/tmp", O_RDONLY | (close_on_exec ? O_CLOEXEC : 0));
        sprintf(path_of, "/proc/self/fdinfo/%d", d);
        FILE *fi = fopen(path_of, "r");
        while (fgets(line, sizeof line, fi))
            if (!strncmp(line, "flags:", 6)) printf("fdinfo says close on exec: %d\n", (strtoul(line + 6, 0, 8) & O_CLOEXEC) != 0);
        fclose(fi), close(d);
    }

    mkdir("/tmp/left", 0755);
    int fd = open("/tmp/left/f", O_CREAT | O_RDWR, 0644);
    struct stat s0, s1;
    for (int way = 0; way < 3; way++) {
        fstat(fd, &s0), usleep(20000);
        if (way == 0) ftruncate(fd, 0);
        if (way == 1) truncate("/tmp/left/f", 0);
        if (way == 2) close(open("/tmp/left/f", O_WRONLY | O_TRUNC));
        fstat(fd, &s1);
        printf("truncated to its own size, way %d: newer %ld\n", way, newer(&s0, &s1));
    }
    write(fd, "hello", 5);
    int in = inotify_init1(IN_NONBLOCK), to[2];
    inotify_add_watch(in, "/tmp/left/f", IN_ACCESS);
    pipe(to);
    off_t at = 0;
    r = sendfile(to[1], fd, &at, 5);
    char b[256];
    printf("sendfile %ld heard %d\n", r, read(in, b, sizeof b) > 0);
    unlink("/tmp/left/f"), rmdir("/tmp/left");
    return 0;
}
