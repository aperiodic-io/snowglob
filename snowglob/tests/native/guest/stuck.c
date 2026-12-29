// stuck: hostile. Our kernel knows a stop call that the host makes again by its number, and answers it once more (flurry/src/enter.rs). This one
// makes the stop call itself, from the right place, always with the same number, for ever: it may keep only itself busy, and can be killed.
#include <stdio.h>
#include <string.h>
#include <unistd.h>
int main(void) {
  // stop: mov $110,%eax; syscall; ret
  static const unsigned char want[] = {0xb8, 110, 0, 0, 0, 0x0f, 0x05, 0xc3};
  for (const unsigned char *p = (void *)0x700000001000; p < (unsigned char *)0x700000003000; p++)
    if (!memcmp(p, want, 8)) {
      printf("found\n"); fflush(stdout);
      for (;;) ((void (*)(long, long, long))p)(0, 0, 1ul << 40);
    }
  printf("no stop call found\n"); return 1;
}
