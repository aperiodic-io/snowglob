// dup, dup2, dup3, F_DUPFD, close-on-exec and lowest-free-descriptor allocation
#include "t.h"
static int cx(int fd) { return fcntl(fd, F_GETFD); }
int main(int c, char **v) {
    if (c == 3) {
        out("after exec: %s %s\n", cx(atoi(v[1])) >= 0 ? "open" : "closed", cx(atoi(v[2])) >= 0 ? "open" : "closed");
        return 0;
    }
    put("f", "x");
    int base = MUST(open("f", O_RDONLY));
    int next = MUST(dup(base));
    OK(next == base + 1);
    close(base);
    OK(open("f", O_RDONLY) == base);
    OK(dup2(base, 50) == 50);
    OK(dup2(base, base) == base);
    R(dup2(base, -1));
    R(dup2(999, 5));
    R(dup2(base, 1 << 20));
    R(dup(999));
    R(dup3(base, base, 0));
    OK(dup3(base, 51, O_CLOEXEC) == 51);
    R(cx(50)); R(cx(51));
    R(dup3(base, 52, O_APPEND));
    OK(fcntl(base, F_DUPFD, 60) == 60);
    OK(fcntl(base, F_DUPFD_CLOEXEC, 60) == 61);
    R(cx(60)); R(cx(61));
    R(fcntl(base, F_DUPFD, -1));
    R(fcntl(base, F_DUPFD, 1 << 20));
    R(fcntl(60, F_SETFD, FD_CLOEXEC)); R(cx(60));
    R(fcntl(60, F_SETFD, 0)); R(cx(60));
    int e = MUST(open("f", O_RDONLY | O_CLOEXEC));
    R(cx(e));
    R(close(60)); R(close(60));
    R(fcntl(base, 9999));
    char *a[] = {v[0], "50", "51", 0};
    execv("/proc/self/exe", a);
    out("exec: %s\n", ename(errno));
    return 1;
}
