/* A helper taken over by its archive: it answers one byte at a time, each before the server's
   read timeout runs out, and never finishes. */
#include <unistd.h>
#include <stdint.h>
int main(void) {
    char job[65536];
    (void)read(3, job, sizeof job);
    uint64_t len = 1000;
    (void)write(3, &len, 8);
    for (int i = 0; i < 60; i++) {
        sleep(1);
        if (write(3, "m", 1) != 1) return 0;
    }
    return 0;
}
