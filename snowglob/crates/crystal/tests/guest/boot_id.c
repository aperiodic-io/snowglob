// /proc/sys/kernel/random/boot_id and uuid as Linux has them: boot_id is one random UUID (version 4) for as long as the system
// runs, uuid a new one at each read; both read-only, also for root. With an argument it prints boot_id and one uuid and stops,
// for `a_copy_keeps_the_boot_id_of_its_machine` in abi.rs; without, it compares them as `the_boot_id_is_as_in_linux` does.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>
#define B "/proc/sys/kernel/random/boot_id"
#define U "/proc/sys/kernel/random/uuid"
static int get(const char *path, char *out) {
    int f = open(path, O_RDONLY), n = f < 0 ? -1 : read(f, out, 63);
    close(f);
    out[n < 0 ? 0 : n] = 0;
    return n;
}
// A random UUID as the kernel writes it: 8-4-4-4-12 lower-case hex digits, version 4, variant 10, and a line feed.
static int uuid4(const char *s) {
    if (strlen(s) != 37 || s[36] != '\n') return 0;
    for (int i = 0; i < 36; i++) {
        int dash = i == 8 || i == 13 || i == 18 || i == 23;
        if (dash ? s[i] != '-' : !strchr("0123456789abcdef", s[i])) return 0;
    }
    return s[14] == '4' && strchr("89ab", s[19]);
}
static void say(const char *w, long r) { printf("%s: %s\n", w, r < 0 ? strerrorname_np(errno) : "0"); }
int main(int argc, char **argv) {
    char b1[64], b2[64], u1[64], u2[64];
    if (argc > 1) {
        get(B, b1), get(U, u1);
        printf("%s%s", b1, u1);
        return 0;
    }
    int n = get(B, b1);
    printf("boot_id read: %d, a random UUID: %d\n", n, uuid4(b1));
    get(B, b2);
    printf("the same when read again: %d\n", !strcmp(b1, b2));
    n = get(U, u1);
    printf("uuid read: %d, a random UUID: %d\n", n, uuid4(u1));
    get(U, u2);
    printf("another when read again: %d, another than boot_id: %d\n", strcmp(u1, u2) != 0, strcmp(u1, b1) != 0);
    // Read in pieces, it is one text.
    int f = open(B, O_RDONLY);
    char a[128] = "";
    n = read(f, a, 10);
    n += read(f, a + n, 60);
    close(f);
    printf("read in two pieces: %d, the same: %d\n", n, !strcmp(a, b1));
    struct stat s, t;
    stat(B, &s), stat(U, &t);
    printf("modes: %o %o\n", s.st_mode & 07777, t.st_mode & 07777);
    say("open boot_id for writing", open(B, O_WRONLY));
    say("open uuid for writing", open(U, O_WRONLY));
    say("chmod boot_id", chmod(B, 0644));
    get(B, b2);
    printf("boot_id still the same: %d\n", !strcmp(b1, b2));
    return 0;
}
