// Threads asleep in futex stand still for their tracer. Meanwhile the waits of half of them end, by a wake, and then the process is
// killed: by the tracer, or because the tracer ends (EXITKILL). Each round prints how it ended. The wake comes only when all stand
// still; a timeout could run out just at the stop. What it returns is not printed: on Linux none of them is in the queue any more.
#define _GNU_SOURCE
#include <fcntl.h>
#include <linux/futex.h>
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/ptrace.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>
#define THREADS 6
static struct shared {
    int word, tid[THREADS + 1];
} *s;
static void *waits(void *p) {
    long i = (long)p;
    __atomic_store_n(&s->tid[i], syscall(SYS_gettid), __ATOMIC_SEQ_CST);
    for (;;)
        syscall(SYS_futex, &s->word, FUTEX_WAIT, 0, 0, 0, 0);
}
static char state(int pid, int t) {
    char path[64], b[256];
    sprintf(path, "/proc/%d/task/%d/stat", pid, t);
    int f = open(path, O_RDONLY), n = read(f, b, 255);
    close(f);
    b[n < 0 ? 0 : n] = 0;
    char *at = strrchr(b, ')');
    return at ? at[2] : '?';
}
static int tracer(int leave) {
    int pid = fork(), st;
    if (!pid) {
        pthread_t t;
        for (long i = 1; i < THREADS; i++)
            pthread_create(&t, 0, waits, (void *)i);
        waits(0);
    }
    for (int i = 0; i < THREADS; i++) {
        while (!__atomic_load_n(&s->tid[i], __ATOMIC_SEQ_CST))
            usleep(50);
        if (ptrace(PTRACE_SEIZE, s->tid[i], 0, leave ? PTRACE_O_EXITKILL : 0))
            return 1;
    }
    for (int i = 0; i < THREADS; i++)
        while (state(pid, s->tid[i]) != 'S')
            usleep(50);
    kill(pid, SIGSTOP);
    // One of them stops for the signal, and when that is passed on, all do.
    int first = waitpid(-1, &st, __WALL);
    if (first < 0 || !WIFSTOPPED(st) || WSTOPSIG(st) != SIGSTOP || ptrace(PTRACE_CONT, first, 0, SIGSTOP))
        return 4;
    for (int i = 0; i < THREADS; i++)
        if (waitpid(s->tid[i], &st, __WALL) != s->tid[i] || !WIFSTOPPED(st))
            return 2;
    // All stand still: now waits end.
    syscall(SYS_futex, &s->word, FUTEX_WAKE, THREADS / 2, 0, 0, 0);
    usleep(1000);
    if (leave)
        return 0;
    kill(pid, SIGKILL);
    for (int i = THREADS - 1; i >= 0; i--)
        if (waitpid(s->tid[i], &st, __WALL) != s->tid[i] || !WIFSIGNALED(st) || WTERMSIG(st) != SIGKILL)
            return 3;
    return 0;
}
int main(void) {
    s = mmap(0, 4096, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
    for (int round = 0; round < 12; round++) {
        int end[2], st;
        char c, text[64];
        memset(s, 0, sizeof *s);
        pipe(end);
        int pid = fork();
        if (!pid) {
            close(end[0]);
            _exit(tracer(round & 1));
        }
        close(end[1]);
        waitpid(pid, &st, 0);
        // The traced process has the other end until it is gone.
        int n = read(end[0], &c, 1);
        close(end[0]);
        write(1, text, sprintf(text, "%d: tracer %d, end %d\n", round, WIFEXITED(st) ? WEXITSTATUS(st) : -1, n));
    }
    return 0;
}
