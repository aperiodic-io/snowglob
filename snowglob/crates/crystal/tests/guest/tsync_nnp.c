// A filter given to all threads with SECCOMP_FILTER_FLAG_TSYNC by a thread with no_new_privs: the others get no_new_privs too,
// as Linux's `seccomp_sync_threads` gives it, or one of them could exec a set-user-ID program under a filter it never agreed to.
#define _GNU_SOURCE
#include <errno.h>
#include <linux/filter.h>
#include <linux/seccomp.h>
#include <pthread.h>
#include <stdio.h>
#include <sys/prctl.h>
#include <sys/syscall.h>
#include <unistd.h>
static int go[2], back[2];
static void *other(void *x) {
    char c;
    read(go[0], &c, 1);
    printf("other: no_new_privs %d seccomp %d\n", prctl(PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0), prctl(PR_GET_SECCOMP, 0, 0, 0, 0));
    write(back[1], "", 1);
    return 0;
}
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    pipe(go);
    pipe(back);
    pthread_t t;
    pthread_create(&t, 0, other, 0);
    printf("no_new_privs: %d\n", prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) ? errno : 0);
    struct sock_filter allow[] = {BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ALLOW)};
    struct sock_fprog p = {1, allow};
    printf("filter: %ld\n", syscall(SYS_seccomp, SECCOMP_SET_MODE_FILTER, SECCOMP_FILTER_FLAG_TSYNC, &p));
    write(go[1], "", 1);
    char c;
    read(back[0], &c, 1);
    pthread_join(t, 0);
    return 0;
}
