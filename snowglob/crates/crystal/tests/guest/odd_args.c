// Calls with arguments at the edge, as Linux 6.18 answers them: mlockall(0), utimes with a million microseconds and with -1, ioprio of
// the best-effort class, and FUTEX_WAKE with 0, which wakes one. K8 of the second outside review; `odd_arguments` in abi.rs.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <linux/futex.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <sys/time.h>
#include <unistd.h>
static int word;
static void *waiter(void *a) {
    syscall(SYS_futex, &word, FUTEX_WAIT_PRIVATE, 0, 0, 0, 0);
    return a;
}
#define SHOW(what, call) do { errno = 0; long r = (call); printf("%s: %ld %s\n", what, r, r < 0 ? strerrorname_np(errno) : ""); } while (0)
int main(void) {
    setbuf(stdout, 0);
    char dir[] = "/tmp/oaXXXXXX", u[64];
    if (!mkdtemp(dir)) return 1;
    snprintf(u, sizeof u, "%s/u", dir);
    SHOW("mlockall 0", mlockall(0));
    SHOW("mlockall of an unknown flag", mlockall(8));
    close(open(u, O_CREAT | O_WRONLY, 0644));
    struct timeval big[2] = {{1, 1000000}, {1, 0}}, neg[2] = {{1, -1}, {1, 0}}, edge[2] = {{1, 999999}, {1, 0}};
    SHOW("utimes 1000000 us", utimes(u, big));
    SHOW("utimes -1 us", utimes(u, neg));
    SHOW("utimes 999999 us", utimes(u, edge));
    SHOW("ioprio_set best-effort 4", syscall(SYS_ioprio_set, 1, 0, (2 << 13) | 4));
    SHOW("ioprio_get after it", syscall(SYS_ioprio_get, 1, 0));
    SHOW("ioprio_get of an unknown which", syscall(SYS_ioprio_get, 9, 0));
    SHOW("futex wake 0 with nobody waiting", syscall(SYS_futex, &word, FUTEX_WAKE_PRIVATE, 0, 0, 0, 0));
    pthread_t t;
    pthread_create(&t, 0, waiter, 0);
    usleep(100000);
    SHOW("futex wake 0 with one waiting", syscall(SYS_futex, &word, FUTEX_WAKE_PRIVATE, 0, 0, 0, 0));
    SHOW("futex wake 1 after it", syscall(SYS_futex, &word, FUTEX_WAKE_PRIVATE, 1, 0, 0, 0));
    pthread_join(t, 0);
    unlink(u);
    rmdir(dir);
    return 0;
}
