/* 16 bytes each from getrandom, /dev/urandom and AT_RANDOM; more if MADV_WIPEONFORK (18) is not refused. */
#include "t.h"
#include <sys/auxv.h>
#include <sys/random.h>
int main(void) {
    char b[49]; getrandom(b, 16, 0); int f = open("/dev/urandom", O_RDONLY); read(f, b + 16, 16);
    memcpy(b + 32, (void *)getauxval(AT_RANDOM), 16); b[48] = '\n'; write(1, b, 49);
    void *p = mmap(0, 4096, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (madvise(p, 4096, 18) != -1 || errno != EINVAL) puts("MADV_WIPEONFORK accepted");
    return 0;
}
