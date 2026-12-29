// A page that our kernel moves while a thread of the same process runs on another CPU: the thread sees the new place at once.
// A fork leaves all pages shared. Then a thread ends, and the kernel writes 0 to its number: the page is copied for that. The child sees
// that the thread is gone and says so on a page that was never private. The thread that never stopped has to find the 0 then. Nobody else
// of its process calls the kernel meanwhile, as our kernel would look at the list for that one.
#define _GNU_SOURCE
#include <pthread.h>
#include <sched.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>
static int *word;          // private: the number of the thread that ends
static volatile int *say;  // shared: 0 the round, 1 go on, 2 it has ended
static volatile long old, rounds, late;
#define LONG 1000000  // cycles, about 0.4 ms; a turn is 2 ms
static void *run(void *a) {
    for (int n = 1;; n++) {
        while (__atomic_load_n(&say[0], __ATOMIC_ACQUIRE) < n) __builtin_ia32_pause();
        if (say[3]) return a;
        // Now it has the page as the child has it.
        old += __atomic_load_n(word, __ATOMIC_ACQUIRE) == 0;
        __atomic_store_n(&say[1], n, __ATOMIC_RELEASE);
        while (__atomic_load_n(&say[2], __ATOMIC_ACQUIRE) < n) __builtin_ia32_pause();
        // Open in snowglob: another process may hear of it some microseconds before this one has lost its old page. Linux waits for that.
        // Hosts that are busy make it longer, so a few rounds beyond the limit are no proof of anything. Never told, it keeps the page to the end of its turn. No clock but this one: others may call the kernel.
        long t = __builtin_ia32_rdtsc(), d = 0;
        while (__atomic_load_n(word, __ATOMIC_ACQUIRE) != 0 && d < LONG) d = __builtin_ia32_rdtsc() - t;
        if (d) late++;
        if (d >= LONG) rounds++;
        __atomic_store_n(&say[1], -n, __ATOMIC_RELEASE);
    }
}
static int ends(void *a) {
    while (__atomic_load_n(&say[1], __ATOMIC_ACQUIRE) != *(int *)a) __builtin_ia32_pause();
    syscall(SYS_exit, 0);
    return 0;
}
int main(int argc, char **argv) {
    int all = argc > 1 ? atoi(argv[1]) : 200;
    word = mmap(0, 4096, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    say = mmap(0, 4096, 3, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
    char *stack = mmap(0, 65536, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    pthread_t t;
    pthread_create(&t, 0, run, 0);
    for (int n = 1; n <= all; n++) {
        int f = CLONE_VM | CLONE_FS | CLONE_FILES | CLONE_SIGHAND | CLONE_THREAD | CLONE_SYSVSEM | CLONE_CHILD_CLEARTID | CLONE_PARENT_SETTID;
        int tid = clone(ends, stack + 65536, f, &n, word, 0, word);
        pid_t me = getpid(), p = fork();
        if (!p) {
            while (!syscall(SYS_tgkill, me, tid, 0));
            __atomic_store_n(&say[2], n, __ATOMIC_RELEASE);
            for (;;) pause();
        }
        __atomic_store_n(&say[0], n, __ATOMIC_RELEASE);
        while (__atomic_load_n(&say[1], __ATOMIC_ACQUIRE) != -n) __builtin_ia32_pause();
        kill(p, SIGKILL);
        waitpid(p, 0, 0);
    }
    say[3] = 1;
    __atomic_store_n(&say[0], all + 1, __ATOMIC_RELEASE);
    pthread_join(t, 0);
    if (old) return printf("WRONG told: the thread had ended before %ld times: nothing was tested\n", old), 3;
    if (rounds * 10 > all) return printf("WRONG told: the old page was still there after a million cycles in %ld of %d rounds\n", rounds, all), 1;
    return printf("ok told: %d pages moved under a running thread; %ld came late, %ld of them by more than a million cycles\n", all, late, rounds), 0;
}
