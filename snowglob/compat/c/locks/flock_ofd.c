// flock and open-file-description locks belong to the open file, not the process
#include "t.h"
#include <sys/file.h>
static int ofd(int fd, int cmd, int type) { struct flock f = {.l_type = type, .l_whence = SEEK_SET, .l_len = 10}; return fcntl(fd, cmd, &f); }
int main(void) {
    gate g = gate_new();
    int a = MUST(open("f", O_CREAT | O_RDWR, 0644)), b = MUST(open("f", O_RDWR)); R(flock(a, LOCK_EX)); R(flock(b, LOCK_EX | LOCK_NB)); R(flock(b, LOCK_SH | LOCK_NB)); int d = MUST(dup(a)); R(flock(d, LOCK_EX | LOCK_NB)); R(flock(a, LOCK_SH)); R(flock(b, LOCK_SH | LOCK_NB)); R(flock(a, LOCK_EX | LOCK_NB)); R(flock(b, LOCK_UN)); R(flock(a, LOCK_EX | LOCK_NB)); close(a); R(flock(b, LOCK_SH | LOCK_NB)); close(d); R(flock(b, LOCK_SH | LOCK_NB)); R(flock(b, LOCK_UN)); R(flock(b, 0)); R(flock(999, LOCK_SH));
    a = MUST(open("f", O_RDWR)); R(flock(a, LOCK_EX)); pid_t p = MUST(fork()); if (!p) { R(flock(a, LOCK_UN)); _exit(0); } reap("child unlocks for all", p); R(flock(b, LOCK_EX | LOCK_NB)); R(flock(b, LOCK_UN)); R(flock(a, LOCK_EX)); p = MUST(fork()); if (!p) { close(a); int r = flock(b, LOCK_EX); await(g); R(r); _exit(0); } ms(30); R(flock(a, LOCK_UN)); post(g); reap("waiter", p); R(flock(b, LOCK_UN));
    R(ofd(a, F_OFD_SETLK, F_WRLCK)); R(ofd(b, F_OFD_SETLK, F_WRLCK)); struct flock f = {.l_type = F_WRLCK, .l_whence = SEEK_SET}; R(fcntl(b, F_OFD_GETLK, &f)); R(f.l_pid); R(ofd(a, F_OFD_SETLK, F_UNLCK)); R(ofd(b, F_OFD_SETLK, F_WRLCK)); f = (struct flock){.l_type = F_WRLCK, .l_whence = SEEK_SET, .l_pid = 5}; R(fcntl(b, F_OFD_SETLK, &f));
    return 0;
}
