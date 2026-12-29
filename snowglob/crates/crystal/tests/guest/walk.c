/* Lists everything below /proc without following links; fails if it is suspiciously deep. */
#define _GNU_SOURCE
#include "t.h"
#include <ftw.h>
static int f(const char *p, const struct stat *s, int t, struct FTW *w) { puts(p); return w->level > 8 || t == FTW_NS; }
int main(void) { return nftw("/proc", f, 20, FTW_PHYS); }
