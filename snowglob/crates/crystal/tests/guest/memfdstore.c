// A program written into a memfd and run while memfd_create's descriptor is open, with a sleep in between, at which the test may store
// the machine and read it back. Used by abi::a_memfd_made_before_a_store.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
int main(int argc, char **argv) {
    if (argc > 1) return 3;
    setbuf(stdout, 0);
    int m = memfd_create("prog", MFD_CLOEXEC), me = open("/proc/self/exe", O_RDONLY);
    char b[65536];
    long n;
    while ((n = read(me, b, sizeof b)) > 0) write(m, b, n);
    nanosleep(&(struct timespec){1, 0}, 0);
    printf("F_GETFL %o; ", fcntl(m, F_GETFL));
    pid_t c = fork();
    if (!c) {
        syscall(SYS_execveat, m, "", (char *[]){"x", "run", 0}, (char *[]){0}, AT_EMPTY_PATH);
        printf("exec %s; ", strerrorname_np(errno));
        _exit(9);
    }
    int s;
    waitpid(c, &s, 0);
    printf("exit %d\n", WEXITSTATUS(s));
    return 0;
}
