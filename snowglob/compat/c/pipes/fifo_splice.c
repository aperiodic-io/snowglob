// named pipes: open rules and EOF; tee and splice; blocking reader woken by writer
#include "t.h"
int main(void) {
    char b[64] = {0};
    R(mkfifo("f", 0644)); R(mkfifo("f", 0644));
    struct stat s; MUST(stat("f", &s)); OK(S_ISFIFO(s.st_mode));
    R(open("f", O_WRONLY | O_NONBLOCK));
    int r = E(open("f", O_RDONLY | O_NONBLOCK)); (void)r; r = MUST(open("f", O_RDONLY | O_NONBLOCK));
    R(read(r, b, 1));
    int w = MUST(open("f", O_WRONLY | O_NONBLOCK)); R(read(r, b, 1)); R(write(w, "abc", 3)); R(read(r, b, 10)); close(w); R(read(r, b, 1)); close(r);
    pid_t p = MUST(fork());
    if (!p) { int fd = MUST(open("f", O_WRONLY)); ms(20); wr(fd, "from child", 10); _exit(0); }
    int fd = MUST(open("f", O_RDONLY)); memset(b, 0, 64);
    while (read(fd, b, 63) == 0) {}
    out("%s\n", b); reap("child", p);
    int x[2], y[2]; MUST(pipe(x)); MUST(pipe(y)); MUST(write(x[1], "splice me", 9));
    R(tee(x[0], y[1], 100, 0)); memset(b, 0, 64); R(read(y[0], b, 63)); out("%s\n", b);
    int o = MUST(open("out", O_CREAT | O_RDWR, 0644)); R(splice(x[0], 0, o, 0, 100, 0)); show("out");
    off_t of = 2; R(splice(o, &of, y[1], 0, 3, 0)); memset(b, 0, 64); R(read(y[0], b, 63)); out("%s\n", b); R(of);
    R(splice(o, 0, o, 0, 1, 0)); R(splice(x[0], &of, y[1], 0, 1, 0));
    return 0;
}
