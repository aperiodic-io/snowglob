// Four threads that draw random numbers without a pause, for draws.py. Each record is (notice, number of the draw, 8 bytes of the value).
// The notice, /dev/sysgenid, is read BEFORE the draw. So a record with the new number was drawn in the copy, and must be the only one with
// its value; one with the old number may have been under way when the copy was made.
#include <fcntl.h>
#include <openssl/rand.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/random.h>
#include <unistd.h>
#define RING 32768
#define AFTER 600
struct rec { uint32_t notice, n; uint8_t v[8]; };
static volatile uint32_t *notice;
static int dev;
static void dump(const char *what, long t, struct rec *r, size_t n) {
    char a[64], b[64];
    snprintf(a, 64, "/work/tmp.%ld", t), snprintf(b, 64, "/work/%s.%ld", what, t);
    int f = open(a, O_CREAT | O_TRUNC | O_WRONLY, 0644);
    if (write(f, r, n * sizeof *r) != (ssize_t)(n * sizeof *r)) _exit(3);
    close(f), rename(a, b);
}
static void *run(void *arg) {
    static struct rec ring[4][RING], after[4][AFTER + 8];
    long t = (long)arg;
    uint32_t mine = *notice, k = 0, stop = 0;
    char s[32] = "/work/stop.0";
    for (uint32_t n = 0;; n++) {
        struct rec r = {*notice, n, {0}};
        uint8_t b[16];
        switch (n % 4) {
        case 0: if (getrandom(b, 16, 0) != 16) _exit(1); break;
        case 1: if (RAND_bytes(b, 16) != 1) _exit(1); break;
        case 2: if (RAND_priv_bytes(b, 16) != 1) _exit(1); break;
        case 3: if (read(dev, b, 16) != 16) _exit(1); break;
        }
        memcpy(r.v, b, 8);
        if (r.notice == mine) {
            ring[t][n % RING] = r;
            if (n % 256 == 0 && !access(s, F_OK)) {
                dump("parent", t, ring[t], RING);
                while (!access(s, F_OK) && *notice == mine) usleep(1000);
                snprintf(s, 32, "/work/stop.%u", ++stop);
            }
            continue;
        }
        if (!k) for (int i = 8; i; i--) after[t][k++] = ring[t][(n - i) % RING];
        after[t][k++] = r;
        if (k == AFTER + 8) {
            dump("copy", t, after[t], k);
            for (;;) pause();
        }
    }
}
int main(void) {
    int f = open("/dev/sysgenid", O_RDONLY);
    notice = mmap(0, 4096, PROT_READ, MAP_SHARED, f, 0), dev = open("/dev/urandom", O_RDONLY);
    pthread_t p[4];
    for (long i = 0; i < 4; i++) pthread_create(p + i, 0, run, (void *)i);
    for (;;) pause();
}
