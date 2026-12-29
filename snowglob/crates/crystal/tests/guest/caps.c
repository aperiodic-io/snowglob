/* What giving up rights does. Run as root. Without arguments: no exec, for qemu-user. "all": exec too. "show": print who we are. */
#include "t.h"
#include <grp.h>
#include <linux/capability.h>
#include <sys/auxv.h>
#include <sys/prctl.h>
#include <sys/sem.h>
#include <sys/sysmacros.h>
#ifndef PR_CAP_AMBIENT
#define PR_CAP_AMBIENT 47
#endif
typedef unsigned long long U;
#define B(n) (1ULL << (n))
static int all;
static char d[64], self[128];
static int get(U *e, U *p, U *i) {
    struct __user_cap_header_struct h = {_LINUX_CAPABILITY_VERSION_3, 0}; struct __user_cap_data_struct x[2] = {0};
    int r = syscall(SYS_capget, &h, x); *e = x[0].effective | (U)x[1].effective << 32; *p = x[0].permitted | (U)x[1].permitted << 32; *i = x[0].inheritable | (U)x[1].inheritable << 32; return r;
}
static int set(U e, U p, U i) {
    struct __user_cap_header_struct h = {_LINUX_CAPABILITY_VERSION_3, 0}; struct __user_cap_data_struct x[2] = {{e, p, i}, {e >> 32, p >> 32, i >> 32}};
    return syscall(SYS_capset, &h, x);
}
static U field(const char *file, const char *k) { char l[256]; U v = -1; FILE *f = fopen(file, "r"); while (f && fgets(l, 256, f)) if (!strncmp(l, k, strlen(k))) v = strtoull(l + strlen(k) + 2, 0, 16); if (f) fclose(f); return v; }
static void who(const char *w) {
    uid_t r, e, s; gid_t a, b, c; U E, Pm, I, bnd = 0, amb = 0; getresuid(&r, &e, &s); getresgid(&a, &b, &c); get(&E, &Pm, &I);
    for (int i = 0; i <= CAP_LAST_CAP; i++) { bnd |= (U)(prctl(PR_CAPBSET_READ, i) == 1) << i; amb |= (U)(prctl(PR_CAP_AMBIENT, 1, i, 0, 0) == 1) << i; }
    printf("  %s: uid %d %d %d gid %d %d %d eff %llx perm %llx inh %llx bound %llx amb %llx keep %d dump %d nnp %d\n", w, r, e, s, a, b, c, E, Pm, I, bnd, amb, prctl(PR_GET_KEEPCAPS), prctl(PR_GET_DUMPABLE), prctl(PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0));
    if (all) printf("  status: %d %d %d %d %d\n", field("/proc/self/status", "CapEff") == E, field("/proc/self/status", "CapPrm") == Pm, field("/proc/self/status", "CapInh") == I, field("/proc/self/status", "CapBnd") == bnd, field("/proc/self/status", "CapAmb") == amb);
}
static void run(const char *n) { char p[128]; snprintf(p, 128, "%s/%s", d, n); execl(p, n, "show", NULL); printf("  exec %s: %s\n", n, strerrorname_np(errno)); }
static int op(const char *n, int fl) { char p[128]; snprintf(p, 128, "%s/%s", d, n); int f = open(p, fl); if (f >= 0) close(f); return f < 0 ? -1 : 0; }
static char *at(const char *n) { static char p[4][128]; static int i; i = (i + 1) & 3; snprintf(p[i], 128, "%s/%s", d, n); return p[i]; }
#define C(name, ...) do { printf("%s\n", name); pid_t _k = fork(); if (_k < 0) return 9; if (!_k) { __VA_ARGS__; _exit(0); } int _s; wait(&_s); if (_s) printf("  status %x\n", _s); } while (0)
static void copy(const char *n, int u, int g, int mode) { char b[65536]; int f = open(self, O_RDONLY), t = open(at(n), O_CREAT | O_WRONLY, 0755), k; while ((k = read(f, b, sizeof b)) > 0) write(t, b, k); close(f); close(t); chown(at(n), u, g); chmod(at(n), mode); }
int main(int c, char **v) {
    setvbuf(stdout, 0, _IONBF, 0); U e, p, i, F = 0;
    if (c > 1 && !strcmp(v[1], "show")) { all = 1; printf("  secure %lu\n", getauxval(AT_SECURE)); who("after exec"); return 0; }
    all = c > 1; umask(022); strcpy(d, "/tmp/cXXXXXX"); mkdtemp(d); chmod(d, 0755); readlink("/proc/self/exe", self, 127);
    /* Containers often lack this one; without it the results are the same everywhere. */
    prctl(PR_CAPBSET_DROP, CAP_SYS_RESOURCE); get(&e, &F, &i); F &= ~B(CAP_SYS_RESOURCE); set(F, F, 0);
    int f = open(at("secret"), O_CREAT | O_RDWR, 0600); write(f, "x", 1); close(f); chown(at("secret"), 1000, 1000);
    close(open(at("mine"), O_CREAT | O_RDWR, 0644)); mkdir(at("closed"), 0700); chown(at("closed"), 1000, 1000); mkdir(at("sticky"), 01777); close(open(at("sticky/a"), O_CREAT, 0644)); chown(at("sticky/a"), 1000, 1000);

    C("start", who("root"));
    C("capset to nothing", P(set(0, 0, 0)); who("now"); P(op("secret", O_RDONLY)); P(op("secret", O_WRONLY)); P(op("closed", O_RDONLY)); P(op("mine", O_RDWR)); P(chroot("/tmp")); P(setuid(1000)); P(setgid(5)); if (all) P(syscall(SYS_setgroups, 1, (gid_t[]){5})); P(chown(at("mine"), 1, 1)); P(chmod(at("secret"), 0644)); P(mknod(at("dev"), S_IFCHR | 0600, makedev(1, 3))); P(unlink(at("sticky/a"))); P(sethostname("x", 1)); P(kill(getppid(), 0)); P(setpriority(PRIO_PROCESS, 0, -5)); P(prctl(PR_CAPBSET_DROP, 5)); P(set(B(0), B(0), 0)); P(set(0, 0, B(0))); P(access(at("secret"), R_OK)); P(setuid(0)));
    C("only effective dropped", P(set(0, F, 0)); P(op("secret", O_RDONLY)); P(set(F, F, 0)); P(op("secret", O_RDONLY)));
    C("effective beyond permitted", P(set(F, B(1), 0)));
    C("read but not write", P(set(B(CAP_DAC_READ_SEARCH), B(CAP_DAC_READ_SEARCH), 0)); P(op("secret", O_RDONLY)); P(op("secret", O_RDWR)); P(op("closed", O_RDONLY)); P(mkdir(at("closed/x"), 0755)));
    C("override", P(set(B(CAP_DAC_OVERRIDE), B(CAP_DAC_OVERRIDE), 0)); P(op("secret", O_RDWR)); P(chmod(at("secret"), 0600)); P(mkdir(at("closed/x"), 0755)); P(rmdir(at("closed/x"))); P(access(at("secret"), X_OK)));
    C("owner's rights", P(set(B(CAP_FOWNER), B(CAP_FOWNER), 0)); P(chmod(at("secret"), 0600)); P(op("secret", O_RDONLY)); P(utimensat(AT_FDCWD, at("secret"), (struct timespec[2]){{1, 0}, {1, 0}}, 0)); P(chown(at("mine"), 1, -1)));
    C("chown only", P(set(B(CAP_CHOWN), B(CAP_CHOWN), 0)); P(chown(at("mine"), 1, 1)); P(chown(at("mine"), 0, 0)); P(chmod(at("secret"), 0600)));
    C("chown of a set-id file", chmod(at("mine"), 06755); chown(at("mine"), 1, 1); chmod(at("mine"), 06755); P(set(B(CAP_CHOWN), B(CAP_CHOWN), 0)); P(chown(at("mine"), 0, 0)));
    chown(at("mine"), 0, 0); chmod(at("mine"), 0644);
    C("set-id bits when writing", struct stat s; int f = open(at("mine"), O_WRONLY); fchmod(f, 06755); write(f, "a", 1); fstat(f, &s); printf("  %o\n", s.st_mode); set(F & ~B(CAP_FSETID), F, 0); write(f, "a", 1); fstat(f, &s); printf("  %o\n", s.st_mode));
    chmod(at("mine"), 0644);
    C("setuid only", P(set(B(CAP_SETUID), B(CAP_SETUID), 0)); P(setgid(5)); P(setuid(1000)); who("now"); P(setuid(0)));
    C("setgid only", P(set(B(CAP_SETGID), B(CAP_SETGID), 0)); P(setuid(1000)); if (all) P(syscall(SYS_setgroups, 1, (gid_t[]){5})); P(setgid(5)); who("now"));
    C("setuid", P(setuid(1000)); who("now"); P(setuid(0)); P(op("secret", O_RDONLY)); P(op("mine", O_RDWR)); P(set(0, 0, 0)); P(set(1, 1, 0)));
    C("seteuid and back", P(seteuid(1000)); who("away"); P(op("closed", O_RDONLY)); P(chown(at("mine"), 1, 1)); P(seteuid(0)); who("back"); P(op("secret", O_RDONLY)));
    C("setresuid keeps root in saved", P(setresuid(1000, 1000, 0)); who("now"); P(setuid(0)); who("back"));
    C("keepcaps", P(prctl(PR_SET_KEEPCAPS, 1)); P(prctl(PR_SET_KEEPCAPS, 2)); P(setuid(1000)); who("now"); P(chown(at("mine"), 0, 0)); P(set(F, F, 0)); P(chown(at("mine"), 0, 0)));
    C("bounding", P(prctl(PR_CAPBSET_DROP, CAP_KILL)); P(prctl(PR_CAPBSET_DROP, 99)); P(prctl(PR_CAPBSET_READ, CAP_KILL)); P(prctl(PR_CAPBSET_READ, 99)); who("now"); P(set(F, F, B(CAP_KILL))); P(set(F, F & ~B(CAP_KILL), 0)); P(set(F & ~B(CAP_KILL), F & ~B(CAP_KILL), 0)); P(set(F & ~B(CAP_KILL), F & ~B(CAP_KILL), B(CAP_KILL))));
    C("ambient", P(prctl(PR_CAP_AMBIENT, 2, CAP_KILL, 0, 0)); P(set(F, F, B(CAP_KILL) | B(CAP_CHOWN))); P(prctl(PR_CAP_AMBIENT, 2, CAP_KILL, 0, 0)); P(prctl(PR_CAP_AMBIENT, 2, CAP_CHOWN, 0, 0)); P(prctl(PR_CAP_AMBIENT, 2, 99, 0, 0)); P(prctl(PR_CAP_AMBIENT, 1, CAP_KILL, 0, 0)); P(prctl(PR_CAP_AMBIENT, 9, 0, 0, 0)); who("raised"); P(prctl(PR_CAP_AMBIENT, 3, CAP_KILL, 0, 0)); P(set(F, F, 0)); who("inheritable gone"); P(prctl(PR_CAP_AMBIENT, 4, 0, 0, 0)));
    C("dumpable", P(prctl(PR_SET_DUMPABLE, 2)); P(prctl(PR_SET_DUMPABLE, 0)); P(prctl(PR_GET_DUMPABLE)); P(prctl(PR_SET_DUMPABLE, 1)); P(prctl(PR_GET_DUMPABLE)));
    C("no new privileges", P(prctl(PR_SET_NO_NEW_PRIVS, 0, 0, 0, 0)); P(prctl(PR_SET_NO_NEW_PRIVS, 1, 1, 0, 0)); P(prctl(PR_GET_NO_NEW_PRIVS, 1, 0, 0, 0)); P(prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0)); P(prctl(PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0)));
    C("others", int q[2]; pipe(q); pid_t k = fork(); if (k < 0) _exit(9); if (!k) { setgid(1000); setuid(1000); write(q[1], "x", 1); pause(); } char x; read(q[0], &x, 1); struct rlimit l; void *h; size_t n;
      P(kill(k, 0)); P(syscall(SYS_prlimit64, k, RLIMIT_CORE, 0, &l)); if (!fork()) { set(0, 0, 0); P(kill(k, 0)); P(syscall(SYS_tkill, k, 0)); P(syscall(SYS_prlimit64, k, RLIMIT_CORE, 0, &l)); if (all) P(syscall(SYS_get_robust_list, k, &h, &n)); _exit(0); } wait(0);
      if (!fork()) { setgid(1000); setuid(1000); P(kill(k, 0)); P(syscall(SYS_prlimit64, k, RLIMIT_CORE, 0, &l)); P(kill(getppid(), 0)); _exit(0); } wait(0); kill(k, 9); wait(0));
    C("system V objects", int s = semget(IPC_PRIVATE, 1, 0600), m = shmget(IPC_PRIVATE, 4096, 0600); struct semid_ds sd; struct shmid_ds hd; semctl(s, 0, IPC_STAT, &sd); sd.sem_perm.uid = 1000; semctl(s, 0, IPC_SET, &sd); shmctl(m, IPC_STAT, &hd); hd.shm_perm.uid = 1000; shmctl(m, IPC_SET, &hd);
      if (!fork()) { setresuid(1001, 1001, 1001); P(semctl(s, 0, GETVAL)); P(shmat(m, 0, SHM_RDONLY) == (void *)-1); P(semctl(s, 0, IPC_RMID)); P(shmctl(m, IPC_RMID, 0)); _exit(0); } wait(0); P(semctl(s, 0, IPC_RMID)); P(shmctl(m, IPC_RMID, 0)));
    if (all) {
        copy("plain", 0, 0, 0755); copy("suid0", 0, 0, 04755); copy("suid1", 1000, 1000, 04755); copy("sgid1", 1000, 1000, 02755); copy("unreadable", 0, 0, 0711);
        C("exec: root stays root", run("plain"));
        C("exec: root gets dropped rights back", set(0, 0, 0); run("plain"));
        C("exec: but not beyond the bounding set", for (int k = 0; k <= CAP_LAST_CAP; k++) if (k != CAP_KILL) prctl(PR_CAPBSET_DROP, k); set(0, 0, 0); run("plain"));
        C("exec: nor with no_new_privs", set(B(CAP_KILL), B(CAP_KILL), 0); prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0); run("plain"));
        C("exec: user", setgid(1000); setuid(1000); run("plain"));
        C("exec: user, unreadable program", setgid(1000); setuid(1000); run("unreadable"));
        C("exec: user, set-uid root", setgid(1000); setuid(1000); run("suid0"));
        C("exec: user, set-uid root, no_new_privs", setgid(1000); setuid(1000); prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0); run("suid0"));
        C("exec: user, set-uid root, bounded", prctl(PR_CAPBSET_DROP, CAP_KILL); setgid(1000); setuid(1000); run("suid0"));
        C("exec: root, set-uid user", run("suid1"));
        C("exec: user, set-gid", setgid(5); setuid(5); run("sgid1"));
        C("exec: ambient", set(F, F, B(CAP_KILL)); prctl(PR_SET_KEEPCAPS, 1); setgid(1000); setuid(1000); set(B(CAP_KILL), B(CAP_KILL), B(CAP_KILL)); P(prctl(PR_CAP_AMBIENT, 2, CAP_KILL, 0, 0)); run("plain"));
        C("exec: ambient, set-uid root", set(F, F, B(CAP_KILL)); prctl(PR_SET_KEEPCAPS, 1); setgid(1000); setuid(1000); set(B(CAP_KILL), B(CAP_KILL), B(CAP_KILL)); prctl(PR_CAP_AMBIENT, 2, CAP_KILL, 0, 0); run("suid0"));
        C("exec: keepcaps ends", prctl(PR_SET_KEEPCAPS, 1); setgid(1000); setuid(1000); run("plain"));
        C("exec: effective user only", seteuid(1000); run("plain"));
        C("exec: script", int f = open(at("s"), O_CREAT | O_WRONLY, 0755); dprintf(f, "#!%s/suid0 show\n", d); close(f); setgid(1000); setuid(1000); execl(at("s"), "s", NULL); P(0));
        /* The other's files in /proc: same user, dumpable or not. */
        for (int dump = 0; dump < 2; dump++) C(dump ? "proc: dumpable" : "proc: not dumpable", int q[2]; pipe(q); pid_t k = fork(); if (k < 0) _exit(9); if (!k) { setgid(1000); setuid(1000); prctl(PR_SET_DUMPABLE, dump); write(q[1], "x", 1); pause(); } char x, b[64], l[256]; read(q[0], &x, 1); struct stat s; sprintf(b, "/proc/%d/environ", k); P(stat(b, &s)); printf("  owner %d\n", s.st_uid); sprintf(b, "/proc/%d/exe", k); P(readlink(b, l, 255) > 0);
            if (!fork()) { setgid(1000); setuid(1000); P(readlink(b, l, 255) > 0); sprintf(b, "/proc/%d/environ", k); P(open(b, O_RDONLY) >= 0); sprintf(b, "/proc/%d/status", k); P(open(b, O_RDONLY) >= 0); P(readlink("/proc/self/exe", l, 255) > 0); P(open("/proc/self/environ", O_RDONLY) >= 0); _exit(0); } wait(0);
            if (!fork()) { set(0, 0, 0); P(readlink(b, l, 255) > 0); _exit(0); } wait(0); kill(k, 9); wait(0));
    }
    { const char *n[] = {"secret", "mine", "sticky/a", "s", "plain", "suid0", "suid1", "sgid1", "unreadable"}; for (int k = 0; k < 9; k++) unlink(at(n[k])); rmdir(at("closed")); rmdir(at("sticky")); rmdir(d); }
    return 0;
}
