// Who may give a network addresses, how many, and what a stored and a copied machine keep of them. For snowglob only: it
// changes the network it starts in, so it stops anywhere else.
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <net/if.h>
#include <sched.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <unistd.h>
static int s;
static int set(const char *n, const char *a) {
    struct ifreq r;
    memset(&r, 0, sizeof r);
    strncpy(r.ifr_name, n, IFNAMSIZ - 1);
    struct sockaddr_in *i = (void *)&r.ifr_addr;
    i->sin_family = AF_INET;
    inet_pton(AF_INET, a, &i->sin_addr);
    return ioctl(s, SIOCSIFADDR, &r) ? errno : 0;
}
// How many SIOCGIFCONF lists, and the last of them.
static void conf(void) {
    struct ifreq r[80];
    struct ifconf c = {.ifc_len = sizeof r, .ifc_req = r};
    int e = ioctl(s, SIOCGIFCONF, &c) ? errno : 0;
    int n = c.ifc_len / (int)sizeof *r;
    printf("conf %d n=%d last=%s %s\n", e, n, r[n - 1].ifr_name, inet_ntoa(((struct sockaddr_in *)&r[n - 1].ifr_addr)->sin_addr));
}
int main(void) {
    char host[64] = "";
    gethostname(host, sizeof host - 1);
    if (strcmp(host, "snowglob")) return 1;
    setvbuf(stdout, 0, _IONBF, 0);
    s = socket(AF_INET, SOCK_DGRAM, 0);
    printf("first network %d %d\n", set("lo:0", "8.7.6.5"), set("eth0", "8.7.6.5"));
    if (!fork()) {
        unshare(CLONE_NEWUSER); // no right over the network it is still in
        printf("another user namespace %d\n", set("lo:0", "8.7.6.5"));
        _exit(0);
    }
    wait(0);
    printf("unshare %d\n", unshare(CLONE_NEWNET) ? errno : 0);
    s = socket(AF_INET, SOCK_DGRAM, 0);
    struct ifreq r;
    memset(&r, 0, sizeof r);
    strcpy(r.ifr_name, "lo");
    r.ifr_flags = IFF_UP;
    ioctl(s, SIOCSIFFLAGS, &r);
    if (!fork()) {
        setuid(1000);
        printf("without the right %d\n", set("lo:0", "8.7.6.5"));
        unshare(CLONE_NEWUSER); // a namespace below has no right over one above
        printf("in a namespace below %d\n", set("lo:0", "8.7.6.5"));
        _exit(0);
    }
    wait(0);
    printf("add %d\n", set("lo:0", "8.7.6.5"));
    conf();
    sleep(5);
    conf();
    printf("move %d\n", set("lo:0", "9.9.9.9"));
    conf();
    sleep(5);
    int n = 0, e = 0;
    char b[IFNAMSIZ];
    for (; n < 100 && !e; n++) {
        snprintf(b, sizeof b, "lo:x%d", n);
        char a[16];
        snprintf(a, sizeof a, "8.7.5.%d", n);
        e = set(b, a);
    }
    printf("added %d then %d\n", n - 1, e);
    conf();
    return 0;
}
