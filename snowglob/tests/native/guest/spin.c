// spin: sleeps between 90 and 190 ms, so that our watchdog may be falling asleep, and then never calls the kernel again.
// Not by the clock: all machines from one image start at the same time, so each would sleep equally long.
#include <unistd.h>
#include <x86intrin.h>
int main(void){usleep(90000+(__rdtsc()*0x9e3779b97f4a7c15UL>>32)%100000);for(;;);}
