// Two processes that wake every 10 ms for ever, as a shell that starts `sleep 1` again and again: tests/resting.rs.
#include <time.h>
#include <unistd.h>

int main(void) {
    fork();
    struct timespec t = {0, 10000000};
    for (;;)
        nanosleep(&t, 0);
}
