// A TCP socket that was never bound, after a connect that was refused: Linux lets listen succeed
// and getsockname keeps the ephemeral port of the attempt. snowglob refused listen (EINVAL) because
// the CALLED flag was set even for a refused blocking connect. Issue #229.
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <netinet/in.h>
#include <unistd.h>
static const char *r(int x) { return x ? strerrorname_np(errno) : "yes"; }
static int eph[64], neph;
static const char *port(int p) {
    static char b[16];
    if (!p) return "0";
    int i; for (i = 0; i < neph && eph[i] != p; i++);
    if (i == neph && neph < 64) eph[neph++] = p;
    sprintf(b, "e%d", i); return b;
}
static void show(const char *what, int f) {
    struct sockaddr_in a; socklen_t l = sizeof a; memset(&a, 0, sizeof a);
    int g = getsockname(f, (struct sockaddr *)&a, &l);
    char ip[INET_ADDRSTRLEN]; inet_ntop(AF_INET, &a.sin_addr, ip, sizeof ip);
    printf("%s: getsockname %s %s:%s\n", what, r(g), g ? "?" : ip, g ? "?" : port(ntohs(a.sin_port)));
}
int main(void) {
    struct sockaddr_in d = {0};
    d.sin_family = AF_INET;
    d.sin_port = htons(1);
    inet_pton(AF_INET, "127.0.0.1", &d.sin_addr);

    /* Blocking connect to a port where nothing listens: refused. */
    int f = socket(AF_INET, SOCK_STREAM, 0);
    int c = connect(f, (struct sockaddr *)&d, sizeof d);
    printf("blocking connect: %s\n", r(c));
    show("after refused blocking connect", f);
    /* Linux lets listen succeed after a refused blocking connect. */
    int li = listen(f, 0);
    printf("listen after refused connect: %s\n", r(li));
    show("after listen", f);
    /* The listener works: another socket can connect to it. */
    if (!li) {
        int f2 = socket(AF_INET, SOCK_STREAM, 0);
        struct sockaddr_in a; socklen_t l = sizeof a;
        getsockname(f, (struct sockaddr *)&a, &l);
        a.sin_addr.s_addr = inet_addr("127.0.0.1");
        c = connect(f2, (struct sockaddr *)&a, sizeof a);
        printf("connect to the new listener: %s\n", r(c));
        int f3 = accept(f, NULL, NULL);
        printf("accept: %s\n", r(f3 < 0 ? -1 : 0));
        if (f3 >= 0) close(f3);
        close(f2);
    }
    close(f);

    /* Non-blocking connect: EINPROGRESS, and listen is refused while it is under way. */
    neph = 0;
    f = socket(AF_INET, SOCK_STREAM | SOCK_NONBLOCK, 0);
    c = connect(f, (struct sockaddr *)&d, sizeof d);
    printf("non-blocking connect: %s\n", r(c));
    show("after non-blocking connect", f);
    li = listen(f, 0);
    printf("listen while connecting: %s\n", r(li));
    /* The call after EINPROGRESS reports the outcome. */
    c = connect(f, (struct sockaddr *)&d, sizeof d);
    printf("second connect: %s\n", r(c));
    show("after second connect", f);
    /* After the refusal is reported, Linux lets listen succeed. */
    li = listen(f, 0);
    printf("listen after reported refusal: %s\n", r(li));
    close(f);

    /* A socket that was bound keeps its address after a refused connect. */
    neph = 0;
    f = socket(AF_INET, SOCK_STREAM, 0);
    struct sockaddr_in b = {0};
    b.sin_family = AF_INET;
    b.sin_port = htons(0);
    inet_pton(AF_INET, "127.0.0.1", &b.sin_addr);
    int bi = bind(f, (struct sockaddr *)&b, sizeof b);
    printf("bind: %s\n", r(bi));
    show("after bind", f);
    c = connect(f, (struct sockaddr *)&d, sizeof d);
    printf("connect on bound socket: %s\n", r(c));
    show("after refused connect on bound socket", f);
    li = listen(f, 0);
    printf("listen on bound socket after refused connect: %s\n", r(li));
    close(f);
    return 0;
}
