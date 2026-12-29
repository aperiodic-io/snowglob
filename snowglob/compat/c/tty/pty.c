// pseudo-terminals: line discipline, echo, canonical and raw mode, signals, window size, hangup
#include "t.h"
#include <poll.h>
#include <sys/ioctl.h>
#include <termios.h>
static volatile int winch; static void h(int s) { winch++; }
static void rd(int fd, const char *w) { char b[256]; struct pollfd p = {fd, POLLIN}; int n = 0, k; while (n < 200 && poll(&p, 1, 100) > 0 && (p.revents & POLLIN) && (k = read(fd, b + n, 200 - n)) > 0) n += k; out("%s:", w); for (int i = 0; i < n; i++) if (b[i] >= ' ' && b[i] < 127) out("%c", b[i]); else out("<%02x>", b[i]); out("\n"); }
int main(void) {
    char b[64]; int m = MUST(open("/dev/ptmx", O_RDWR | O_NOCTTY)); R(grantpt(m)); R(unlockpt(m)); char *n = ptsname(m); OK(n && !strncmp(n, "/dev/pts/", 9)); int s = MUST(open(n, O_RDWR | O_NOCTTY)); R(isatty(s)); R(isatty(m)); struct stat st; MUST(fstat(s, &st)); OK(S_ISCHR(st.st_mode));
    struct termios t; R(tcgetattr(s, &t)); OK(t.c_lflag & ICANON); OK(t.c_lflag & ECHO); OK(t.c_oflag & OPOST); wr(m, "hello\n", 6); rd(s, "slave reads"); rd(m, "echo"); wr(s, "out\n", 4); rd(m, "master reads"); wr(m, "abc\177d\n", 6); rd(s, "erase"); rd(m, "echo of erase"); wr(m, "part", 4); struct pollfd p = {s, POLLIN}; R(poll(&p, 1, 50)); wr(m, "\004", 1); rd(s, "after ^D"); rd(m, "echo"); wr(m, "\004", 1); R(read(s, b, 9));
    cfmakeraw(&t); R(tcsetattr(s, TCSANOW, &t)); wr(m, "x\r\003", 3); rd(s, "raw"); rd(m, "raw echo"); wr(s, "a\n", 2); rd(m, "raw output"); struct winsize w = {25, 80}; R(ioctl(m, TIOCSWINSZ, &w)); w = (struct winsize){0}; R(ioctl(s, TIOCGWINSZ, &w)); out("%d x %d\n", w.ws_row, w.ws_col); R(tcgetpgrp(s));
    pid_t c = MUST(fork()); if (!c) { close(m); setsid(); signal(SIGWINCH, h); R(ioctl(s, TIOCSCTTY, 0)); OK(tcgetpgrp(s) == getpgrp()); int y = E(open("/dev/tty", O_RDWR)); close(y); tcgetattr(s, &t); t.c_lflag |= ISIG | ICANON; tcsetattr(s, TCSANOW, &t); wr(s, "R", 1); while (!winch) ms(1); out("winch\n"); wr(s, "W", 1); pause(); _exit(0); }
    read(m, b, 1); w = (struct winsize){30, 90}; ioctl(m, TIOCSWINSZ, &w); read(m, b, 1); wr(m, "\003", 1); reap("^C", c); c = MUST(fork()); if (!c) { setsid(); s = MUST(open(n, O_RDWR)); close(m); wr(s, "R", 1); pause(); _exit(0); } close(s); read(m, b, 1); close(m); reap("hangup", c);
    return 0;
}
