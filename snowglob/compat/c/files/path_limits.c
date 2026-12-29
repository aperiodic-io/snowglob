// NAME_MAX, PATH_MAX, symlink depth, repeated slashes, names with odd bytes
#include "t.h"
int main(void) {
    char n[300], p[5000];
    memset(n, 'a', sizeof n);
    n[255] = 0; E(open(n, O_CREAT | O_WRONLY, 0644));
    R(unlink(n));
    n[255] = 'a'; n[256] = 0; R(open(n, O_CREAT | O_WRONLY, 0644));
    R(mkdir(n, 0755));
    for (int i = 0; i < 4999; i++) p[i] = i % 2 ? '/' : '.';
    p[4999] = 0; R(open(p, O_RDONLY));
    p[4095] = 0; E(open(p, O_RDONLY));
    p[4096 - 0] = 0; p[4095] = '/'; R(open(p, O_RDONLY));
    MUST(mkdir("d", 0755)); put("d/f", "x");
    E(open("d////f", O_RDONLY)); E(open(".//d/./../d/f", O_RDONLY));
    E(open("odd \n\xff\x01name", O_CREAT | O_WRONLY, 0644));
    R(access("odd \n\xff\x01name", F_OK));
    put("s0", "deep");
    for (int i = 1; i <= 41; i++) {
        char a[8], b[8];
        snprintf(a, 8, "s%d", i - 1); snprintf(b, 8, "s%d", i);
        MUST(symlink(a, b));
    }
    show("s40"); show("s41");
    R(pathconf(".", _PC_NAME_MAX)); R(pathconf(".", _PC_PATH_MAX));
    return 0;
}
