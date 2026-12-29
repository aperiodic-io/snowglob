// What a process has to give back at its end (SEM_UNDO) is one entry for each semaphore it touched, kept by the kernel:
// memory of the machine.
#define _GNU_SOURCE
#include <errno.h>
#include <poll.h>
#include <signal.h>
#include <stdio.h>
#include <sys/ipc.h>
#include <sys/sem.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#define SETS 100
#define IN 500
static int id[SETS];
static int all(int d) {
    static struct sembuf op[IN];
    for (int s = 0; s < SETS; s++) {
        for (int k = 0; k < IN; k++) op[k] = (struct sembuf){k, d, SEM_UNDO};
        if (semop(id[s], op, IN)) return errno;
    }
    return 0;
}
int main(void) {
    for (int s = 0; s < SETS; s++)
        if ((id[s] = semget(IPC_PRIVATE, IN, 0600)) < 0) return 1;
    int p[2], n = 0;
    static pid_t pid[200];
    char c = 0;
    pipe(p);
    while (n < 200) {
        if ((pid[n] = fork()) == 0) {
            int e = all(1);
            write(p[1], !e ? "y" : e == ENOMEM ? "m" : "?", 1);
            for (;;) pause();
        }
        struct pollfd r = {p[0], POLLIN, 0};
        if (pid[n] < 0 || poll(&r, 1, 10000) != 1 || read(p[0], &c, 1) != 1 || c != 'y') break;
        n++;
    }
    printf("%d processes, then %s\n", n, c == 'm' ? "ENOMEM" : "something else");
    for (int i = 0; i <= n && i < 200; i++) kill(pid[i], SIGKILL);
    while (wait(0) > 0) {}
    // What they held is free again, and was given back to the semaphores.
    int e = all(1);
    printf("after they ended: %d, value %d\n", e, semctl(id[0], 0, GETVAL));
    return 0;
}
