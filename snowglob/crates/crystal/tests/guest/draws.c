#include <stdio.h>
#include <sys/random.h>
// Draws random bytes from deep in the stack, so that each draw has much that could be noted of it.
static int deep(int n) {
    volatile unsigned long pad[32];
    for (int i = 0; i < 32; i++) pad[i] = (unsigned long)&pad[i];
    if (n) return deep(n - 1) + (pad[0] != 0);
    char b;
    for (int i = 0; i < 40000; i++) getrandom(&b, 1, 0);
    return 0;
}
int main(void) { return deep(20) != 20; }
