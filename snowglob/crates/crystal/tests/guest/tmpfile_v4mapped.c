// Issue #172: linkat of an O_TMPFILE file through /proc/self/fd, and AF_INET6 UDP connect/disconnect with v4-mapped addresses.
// What apk 3 and glibc's getaddrinfo (AI_V4MAPPED) need, compared with Linux.
// Port numbers are not printed: hosts allocate them differently. O_TMPFILE is reported as unsupported where the
// host's file system refuses it (virtiofs, some network filesystems), which is a difference of the setup, not a finding.
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <netinet/in.h>
#include <unistd.h>
static const char *er(long r) { return r < 0 ? strerrorname_np(errno) : "ok"; }
#define E(what, x) do { errno = 0; long _r = (long)(x); printf("%s %s %ld; ", what, er(_r), _r < 0 ? -1 : _r); } while (0)
#define T(name, ...) do { printf("%s: ", name); pid_t _k = fork(); if (!_k) { alarm(10); __VA_ARGS__; _exit(0); } int _s; waitpid(_k, &_s, 0); if (WIFSIGNALED(_s)) printf("killed by %d", WTERMSIG(_s)); puts(""); } while (0)

int main(void) {
    setbuf(stdout, 0);
    T("O_TMPFILE linkat",
      char dir[] = "/tmp/tvXXXXXX";
      if (!mkdtemp(dir) || chdir(dir)) _exit(1);
      int f = open(".", O_TMPFILE | O_RDWR, 0600);
      if (f < 0 && errno == EOPNOTSUPP) { printf("open EOPNOTSUPP (host fs); "); _exit(0); }
      E("open", f >= 0 ? 0 : -1);
      if (f < 0) _exit(0);
      write(f, "tmp", 3);
      struct stat st; fstat(f, &st);
      printf("links %ld; ", (long)st.st_nlink);
      char p[64]; snprintf(p, 64, "/proc/self/fd/%d", f);
      E("linkat via /proc/self/fd", linkat(AT_FDCWD, p, AT_FDCWD, "kept", AT_SYMLINK_FOLLOW));
      fstat(f, &st); printf("links %ld; ", (long)st.st_nlink);
      E("linkat AT_EMPTY_PATH", linkat(f, "", AT_FDCWD, "kept2", AT_EMPTY_PATH));
      fstat(f, &st); printf("links %ld; ", (long)st.st_nlink);
    );
    T("V4MAPPED UDP",
      int s = socket(AF_INET6, SOCK_DGRAM, 0);
      E("socket", s >= 0 ? 0 : -1);
      if (s < 0) _exit(0);
      struct sockaddr_in6 dst;
      memset(&dst, 0, sizeof dst);
      dst.sin6_family = AF_INET6;
      dst.sin6_port = htons(12345);
      dst.sin6_addr = in6addr_loopback;
      dst.sin6_addr.s6_addr[10] = 0xff; dst.sin6_addr.s6_addr[11] = 0xff;
      dst.sin6_addr.s6_addr[12] = 127; dst.sin6_addr.s6_addr[15] = 1;
      E("connect v4-mapped", connect(s, (struct sockaddr *)&dst, sizeof dst));
      struct sockaddr_in6 local; socklen_t sl = sizeof local;
      memset(&local, 0, sizeof local);
      E("getsockname", getsockname(s, (struct sockaddr *)&local, &sl));
      printf("mapped %d; ", IN6_IS_ADDR_V4MAPPED(&local.sin6_addr));
      struct sockaddr_in6 unspec; memset(&unspec, 0, sizeof unspec);
      unspec.sin6_family = AF_UNSPEC;
      E("disconnect AF_UNSPEC", connect(s, (struct sockaddr *)&unspec, sizeof unspec));
      memset(&local, 0, sizeof local); sl = sizeof local;
      E("getsockname after disc", getsockname(s, (struct sockaddr *)&local, &sl));
      char buf[INET6_ADDRSTRLEN]; inet_ntop(AF_INET6, &local.sin6_addr, buf, sizeof buf);
      printf("local %s; ", buf);
      E("reconnect v4-mapped", connect(s, (struct sockaddr *)&dst, sizeof dst));
      memset(&local, 0, sizeof local); sl = sizeof local;
      E("getsockname after recon", getsockname(s, (struct sockaddr *)&local, &sl));
      printf("mapped %d; ", IN6_IS_ADDR_V4MAPPED(&local.sin6_addr));
    );
    return 0;
}
