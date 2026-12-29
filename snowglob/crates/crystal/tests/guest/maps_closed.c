// Who may not look any more reads nothing through a file opened before: the list is made at the read, so it would show what
// the process is now (after an execve that gives it more rights, another program's).
#include <fcntl.h>
#include <stdio.h>
#include <sys/prctl.h>
#include <sys/wait.h>
#include <unistd.h>
int main(void) {
    int go[2], done[2]; char c = 0, path[64], b[100];
    pipe(go), pipe(done);
    pid_t p = fork();
    if (!p) { read(go[0], &c, 1); prctl(PR_SET_DUMPABLE, 0); write(done[1], &c, 1); read(go[0], &c, 1); _exit(0); }
    snprintf(path, sizeof path, "/proc/%d/maps", p);
    int f = open(path, O_RDONLY);
    printf("before: %d\n", read(f, b, sizeof b) == sizeof b);
    write(go[1], &c, 1), read(done[0], &c, 1);
    printf("opened anew: %d\n", open(path, O_RDONLY) >= 0);
    printf("after: %zd\n", read(f, b, sizeof b));
    write(go[1], &c, 1), wait(0);
    return 0;
}
