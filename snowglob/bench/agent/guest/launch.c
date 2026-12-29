/* launch CPU_CGROUP_DIR:MEMORY_CGROUP_DIR [chroot DIR] -- ARGV: join both cgroups, optionally chroot, exec. */
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>
int main(int c, char **v) {
  const char *root = 0;
  int i = 2;
  if (c > 4 && !strcmp(v[2], "chroot")) root = v[3], i = 4;
  if (c < i + 2 || strcmp(v[i], "--")) return 125;
  for (char *d = strtok(v[1], ":"); d; d = strtok(0, ":")) {
    char p[512];
    snprintf(p, sizeof p, "%s/cgroup.procs", d);
    int f = open(p, O_WRONLY);
    if (f < 0 || write(f, "0", 1) != 1) return perror(p), 125;
    close(f);
  }
  if (root && (chroot(root) || chdir("/"))) return perror(root), 125;
  execvp(v[i + 1], v + i + 1);
  return perror(v[i + 1]), 127;
}
