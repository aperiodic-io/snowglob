/* PID 1 for the TCG virtual machines: load modules, mount the read-only root, run one command, power off.
 * The command arrives on the kernel command line as snowglob.cmd=<hex of argv joined by \x01>[.<uid>]. Its stdin/stdout is
 * the virtio console, so kernel messages never mix with the output. */
#include <fcntl.h>
#include <grp.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mount.h>
#include <sys/reboot.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <termios.h>
#include <unistd.h>

static void die(const char *m) { perror(m); sync(); reboot(RB_AUTOBOOT); for (;;) pause(); }
int main(void) {
  char line[4096] = "", mod[64];
  mkdir("/proc", 0755); mkdir("/dev", 0755); mkdir("/lower", 0755); mkdir("/rw", 0755); mkdir("/root", 0755);
  mount("proc", "/proc", "proc", 0, 0); mount("dev", "/dev", "devtmpfs", 0, 0);
  FILE *f = fopen("/modules", "r");
  while (f && fscanf(f, "%63s", mod) == 1) { int fd = open(mod, O_RDONLY); if (fd < 0 || syscall(SYS_finit_module, fd, "", 0)) perror(mod); close(fd); }
  for (int i = 0; i < 2000 && access("/dev/vda", 0); i++) usleep(1000);
  if (mount("/dev/vda", "/lower", "squashfs", MS_RDONLY, 0)) die("squashfs");
  if (mount("rw", "/rw", "tmpfs", 0, 0)) die("tmpfs");
  mkdir("/rw/u", 0755); mkdir("/rw/w", 0755);
  if (mount("root", "/root", "overlay", 0, "lowerdir=/lower,upperdir=/rw/u,workdir=/rw/w")) die("overlay");
  mount("proc", "/root/proc", "proc", 0, 0); mount("/dev", "/root/dev", 0, MS_MOVE, 0); mount("tmp", "/root/tmp", "tmpfs", 0, 0);
  f = fopen("/root/proc/cmdline", "r"); if (f) { if (!fgets(line, sizeof line, f)) die("cmdline"); fclose(f); }
  if (chroot("/root") || chdir("/")) die("chroot");
  char *h = strstr(line, "snowglob.cmd="), buf[2048], *av[64]; int n = 0, k = 0; if (!h) die("no command"); h += 9;
  for (unsigned c; h[0] && h[1] && sscanf(h, "%2x", &c) == 1 && h[0] != '.'; h += 2) buf[n++] = c;
  buf[n] = 0; int uid = *h == '.' ? atoi(h + 1) : 0;
  for (char *s = strtok(buf, "\x01"); s; s = strtok(0, "\x01")) av[k++] = s;
  av[k] = 0;
  int fd = -1; for (int i = 0; i < 2000 && (fd = open("/dev/hvc0", O_RDWR)) < 0; i++) usleep(1000);
  if (fd < 0) die("hvc0");
  struct termios t; tcgetattr(fd, &t); cfmakeraw(&t); tcsetattr(fd, TCSANOW, &t);
  pid_t p = fork();
  if (p == 0) { setsid(); dup2(fd, 0); dup2(fd, 1); dup2(fd, 2);
    setenv("PATH", "/usr/local/bin:/usr/bin:/bin:/sbin", 1); setenv("HOME", "/root", 1); setenv("PYTHONHASHSEED", "0", 1); setenv("PYTHONDONTWRITEBYTECODE", "1", 1); setenv("LC_ALL", "C", 1);
    if (uid) { gid_t g = uid; if (setgroups(1, &g) || setgid(uid) || setuid(uid)) _exit(125); }
    execvp(av[0], av); perror(av[0]); _exit(127); }
  int st; waitpid(p, &st, 0); tcdrain(fd); reboot(RB_AUTOBOOT); /* qemu runs with -no-reboot: this ends the VM */
  for (;;) pause();
}
