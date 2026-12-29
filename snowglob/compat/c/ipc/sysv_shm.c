// SysV shared memory: create, attach across fork, removal while attached, errors, IPC_STAT
#include "t.h"
#include <sys/ipc.h>
#include <sys/shm.h>
int main(void) {
    int id = MUST(shmget(IPC_PRIVATE, 10000, IPC_CREAT | 0600)); char *a = shmat(id, 0, 0); OK(a != (void *)-1); OK(((uintptr_t)a & 4095) == 0); R(a[0] | a[9999]); strcpy(a, "parent");
    struct shmid_ds d; R(shmctl(id, IPC_STAT, &d)); out("size %ld nattch %ld mode %o\n", (long)d.shm_segsz, (long)d.shm_nattch, d.shm_perm.mode & 0777); OK(d.shm_cpid == getpid());
    pid_t p = MUST(fork()); if (!p) { shmctl(id, IPC_STAT, &d); out("in child nattch %ld, sees %s\n", (long)d.shm_nattch, a); strcpy(a, "child"); char *b = shmat(id, 0, SHM_RDONLY); out("second attach %s, distinct %d\n", b, a != b); R(shmdt(b)); R(shmdt(b)); _exit(0); } reap("child", p);
    out("%s\n", a); shmctl(id, IPC_STAT, &d); R(d.shm_nattch); key_t k = 0x4d6f7465; int n = MUST(shmget(k, 4096, IPC_CREAT | IPC_EXCL | 0600)); R(shmget(k, 4096, IPC_CREAT | IPC_EXCL | 0600)); OK(shmget(k, 0, 0) == n); R(shmget(k, 8192, 0)); R(shmget(k + 1, 4096, 0)); R(shmget(IPC_PRIVATE, 0, IPC_CREAT));
    R(shmctl(id, IPC_RMID, 0)); out("still mapped: %s\n", a); R(shmctl(id, IPC_STAT, &d)); OK(d.shm_perm.mode & SHM_DEST); R(shmdt(a)); R(shmctl(id, IPC_STAT, &d)); R(shmat(id, 0, 0)); R(shmat(n, (void *)1, 0)); R(shmdt((void *)4096)); d.shm_perm.mode = 0400; d.shm_perm.uid = 1000; d.shm_perm.gid = 0; R(shmctl(n, IPC_SET, &d));
    p = MUST(fork()); if (!p) { setgid(1); setuid(1001); R(shmat(n, 0, 0)); R(shmctl(n, IPC_RMID, 0)); _exit(0); } reap("other user", p); p = MUST(fork()); if (!p) { shmat(n, 0, 0); execl("/no", "x", (char *)0); _exit(0); } reap("child", p); R(shmctl(n, IPC_STAT, &d)); R(d.shm_nattch); R(shmctl(n, IPC_RMID, 0));
    return 0;
}
