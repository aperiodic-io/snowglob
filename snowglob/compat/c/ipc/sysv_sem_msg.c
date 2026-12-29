// SysV semaphores with undo and blocking; message queues by type
#include "t.h"
#include <sys/ipc.h>
#include <sys/msg.h>
#include <sys/sem.h>
union semun { int val; struct semid_ds *buf; unsigned short *array; };
static int op(int id, int n, int v, int f) { struct sembuf b = {n, v, f}; return semop(id, &b, 1); }
int main(void) {
    gate g = gate_new();
    int id = MUST(semget(IPC_PRIVATE, 3, IPC_CREAT | 0600)); unsigned short v[3] = {1, 2, 0}; union semun u = {.array = v}; R(semctl(id, 0, SETALL, u)); R(op(id, 0, -1, 0)); R(op(id, 0, -1, IPC_NOWAIT)); R(op(id, 1, 5, 0)); R(semctl(id, 1, GETVAL)); R(op(id, 9, 1, 0)); R(op(id, 2, 0, 0)); R(op(id, 1, 0, IPC_NOWAIT));
    struct sembuf both[2] = {{1, -1, IPC_NOWAIT}, {2, -1, IPC_NOWAIT}}; R(semop(id, both, 2)); R(semctl(id, 1, GETVAL)); struct timespec t = {0, 20000000}; struct sembuf b = {2, -1, 0}; R(semtimedop(id, &b, 1, &t));
    pid_t p = MUST(fork()); if (!p) { op(id, 2, 1, SEM_UNDO); op(id, 0, 1, 0); ms(20); _exit(0); } R(op(id, 0, -1, 0)); R(semctl(id, 2, GETVAL)); reap("child", p); R(semctl(id, 2, GETVAL));
    p = MUST(fork()); if (!p) { int r = op(id, 2, -1, 0), e = errno; await(g); errno = e; out("waiter: %d %s\n", r, ename(errno)); _exit(0); } while (semctl(id, 2, GETNCNT) != 1) ms(1); R(semctl(id, 0, IPC_RMID)); post(g); reap("waiter", p); R(semctl(id, 0, GETVAL));
    struct m { long t; char b[32]; } m; int q = MUST(msgget(IPC_PRIVATE, IPC_CREAT | 0600)); for (int i = 1; i <= 3; i++) { m.t = i; snprintf(m.b, 32, "message %d", i); R(msgsnd(q, &m, 10, 0)); } R(msgrcv(q, &m, 32, 2, 0)); out("%s\n", m.b); R(msgrcv(q, &m, 4, 0, 0)); R(msgrcv(q, &m, 4, 0, MSG_NOERROR)); R(m.t); R(msgrcv(q, &m, 32, -5, 0)); R(m.t); R(msgrcv(q, &m, 32, 0, IPC_NOWAIT)); m.t = 0; R(msgsnd(q, &m, 1, 0)); struct msqid_ds d; R(msgctl(q, IPC_STAT, &d)); R(d.msg_qnum); R(msgctl(q, IPC_RMID, 0)); R(msgsnd(q, &m, 1, 0));
    return 0;
}
