// Guest for the pdeathsig / set-uid-exec test (../pdeath.rs). At an exec Linux runs BOTH begin_new_exec --
// which clears the parent-death signal and lowers dumpability for a "secure" exec (bprm->secureexec: a gained
// capability, or an effective id that ends up unequal to the real id) -- AND commit_creds, which clears on a
// change of the effective (hence fs) uid or gid. Without either, an ordinary user can choose the signal a
// more-privileged image receives when its parent dies. Three scenarios, each using a set-uid binary:
//
//   s1  uid 1000 arms PR_SET_PDEATHSIG=SIGKILL, execs a set-uid-root binary (euid 1000 -> 0, a change AND
//       secure). The parent dies. aliveA printed iff the signal was cleared.
//
//   s2  already root (euid 0, ruid 1000), arms the signal, execs the set-uid-root binary again so euid stays
//       0 -- NO change of ids, but euid != ruid, so secure. aliveB iff cleared. (A change-only rule misses it.)
//
//   s3  already root (euid 0, ruid 1000), arms the signal, execs a binary set-uid to 1000: euid 0 -> 1000, a
//       change, but ends == ruid, so NOT secure. aliveC iff cleared. (A secureexec-only rule misses it.)
//
// Each prints "<tag> euid=<e> dumpable=<d> " on arrival, then "alive<tag>" after a sleep; the sleep is when
// the parent dies, so a kept signal drops the alive line. dumpable is read on the spot so Linux decides it.
#define _GNU_SOURCE
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/prctl.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>

static void out(const char *s) { write(1, s, strlen(s)); }

static int elevated(const char *tag) {
    char b[96];
    int n = snprintf(b, sizeof b, "%s euid=%d dumpable=%d ", tag, geteuid(), prctl(PR_GET_DUMPABLE));
    write(1, b, n);
    usleep(400000);
    n = snprintf(b, sizeof b, "alive%s\n", tag);
    write(1, b, n);
    return 0;
}

// Copy this binary to `path` and make it set-uid to `owner`.
static int make_suid(const char *argv0, const char *path, int owner) {
    int in = open(argv0, O_RDONLY), o = open(path, O_WRONLY | O_CREAT | O_TRUNC, 0700);
    if (in < 0 || o < 0) return -1;
    char buf[65536];
    ssize_t r;
    while ((r = read(in, buf, sizeof buf)) > 0)
        for (ssize_t w = 0; w < r;) {
            ssize_t k = write(o, buf + w, r - w);
            if (k <= 0) return -1;
            w += k;
        }
    close(in);
    close(o);
    return chown(path, owner, owner) || chmod(path, 04755) ? -1 : 0;
}

// Fork a uid-1000 "parent" that steps down to `child` and then dies, so the child meets its parent's death.
static void scenario(void (*child)(char **), char **argv, int resuid) {
    pid_t u = fork();
    if (u == 0) {
        // resuid: keep euid 0 while real id drops to 1000 (s2, s3). else: fully become uid 1000 (s1).
        int bad = resuid ? setresuid(1000, 0, 0) : (setgid(1000) || setuid(1000));
        if (bad) {
            out("drop-failed\n");
            _exit(1);
        }
        if (fork() == 0) {
            child(argv);
            out("exec-failed\n");
            _exit(127);
        }
        usleep(120000);
        _exit(0); // the parent dies -> the signal fires iff it was not cleared
    }
    waitpid(u, 0, 0);
    usleep(600000);
}

static void s1_child(char **argv) {
    prctl(PR_SET_PDEATHSIG, SIGKILL);
    execl(argv[0], argv[0], "A", (char *)0);
}
static void s2_child(char **argv) {
    // euid 0, ruid 1000: arm, then exec the set-uid-root binary -> euid stays 0 (no change), euid != ruid.
    prctl(PR_SET_PDEATHSIG, SIGKILL);
    execl(argv[0], argv[0], "B", (char *)0);
}
static void s3_child(char **argv) {
    (void)argv;
    // euid 0, ruid 1000: arm, then exec the set-uid-1000 binary -> euid 0 -> 1000 (change), ends == ruid.
    prctl(PR_SET_PDEATHSIG, SIGKILL);
    execl("./g1000", "./g1000", "C", (char *)0);
}

int main(int argc, char **argv) {
    if (argc > 1 && !strcmp(argv[1], "A")) return elevated("A");
    if (argc > 1 && !strcmp(argv[1], "B")) return elevated("B");
    if (argc > 1 && !strcmp(argv[1], "C")) return elevated("C");

    if (chown(argv[0], 0, 0) || chmod(argv[0], 04755) || make_suid(argv[0], "./g1000", 1000)) {
        out("setup-failed\n");
        return 1;
    }
    scenario(s1_child, argv, 0);
    scenario(s2_child, argv, 1);
    scenario(s3_child, argv, 1);
    out("done\n");
    return 0;
}
