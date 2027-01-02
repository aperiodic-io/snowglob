// TIOCSCTTY on a terminal that is already another session's: taking it away with arg 1 needs CAP_SYS_ADMIN in the first user
// namespace, which a user namespace of one's own doesn't give, and a descriptor not open for reading can't make a terminal one's
// own without it either. The session that has it keeps it.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <sched.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/ioctl.h>
#include <sys/wait.h>
#include <unistd.h>
static int ready[2], done[2];
int main(void) {
    int m = posix_openpt(O_RDWR | O_NOCTTY);
    if (m < 0 || grantpt(m) || unlockpt(m)) return 1;
    char *name = ptsname(m);
    setvbuf(stdout, 0, _IONBF, 0);
    pipe(ready);
    pipe(done);
    pid_t first = fork();
    if (first == 0) {
        setsid();
        int t = open(name, O_RDWR | O_NOCTTY);
        printf("first takes it: %d\n", ioctl(t, TIOCSCTTY, 0) ? errno : 0);
        write(ready[1], "", 1);
        char c;
        read(done[0], &c, 1);
        pid_t sid = 0;
        printf("first still has it: %d", ioctl(t, TIOCGSID, &sid) ? errno : 0);
        printf(" %d\n", sid == getpid());
        _exit(0);
    }
    char c;
    read(ready[0], &c, 1);
    pid_t second = fork();
    if (second == 0) {
        setsid();
        // No rights in the first user namespace, whoever runs this.
        int u = unshare(CLONE_NEWUSER) ? errno : 0;
        printf("own user namespace: %d\n", u);
        int t = open(name, O_RDWR | O_NOCTTY);
        printf("second without arg: %d\n", ioctl(t, TIOCSCTTY, 0) ? errno : 0);
        printf("second takes it away: %d\n", ioctl(t, TIOCSCTTY, 1) ? errno : 0);
        _exit(0);
    }
    waitpid(second, 0, 0);
    write(done[1], "", 1);
    waitpid(first, 0, 0);
    // A terminal nobody has, by a descriptor open only for writing.
    pid_t third = fork();
    if (third == 0) {
        setsid();
        unshare(CLONE_NEWUSER);
        int t = open(name, O_WRONLY | O_NOCTTY);
        printf("write only: %d\n", ioctl(t, TIOCSCTTY, 0) ? errno : 0);
        int r = open(name, O_RDONLY | O_NOCTTY);
        printf("read only: %d\n", ioctl(r, TIOCSCTTY, 0) ? errno : 0);
        _exit(0);
    }
    waitpid(third, 0, 0);
    return 0;
}
