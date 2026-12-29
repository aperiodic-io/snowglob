// How far down the stack is mapped, asked as musl does (pthread_getattr_np): mremap page by page until it is not there.
// As on Linux: about 132 KB at first, more after use; what lies below can still be used. Must print the same as natively.
#define _GNU_SOURCE
#include <errno.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
static long probe(char*from){char*p=(char*)((unsigned long)from&~4095ul);long n=0;errno=0;while(n<4096&&mremap(p-n*4096-4096,4096,8192,0)==MAP_FAILED&&errno==ENOMEM)n++;return errno==EFAULT?n:-errno;}
__attribute__((noinline)) static int use(int kb){volatile char b[1024];memset((char*)b,kb,1024);return kb?use(kb-1)+b[5]:b[7];}
int main(int c,char**v){char x;long a=probe(&x);use(1000);long b=probe(&x);use(3000);long d=probe(&x);
  printf("%s stack: first under 40 pages %d, after 1 MB at least 250 %d, after 3 MB at least 750 %d, never the whole 8 MB %d\n",a>0&&a<40&&b>=250&&d>=750&&d<1500?"ok":"WRONG",a>0&&a<40,b>=250,d>=750,d<1500);return!(a>0&&a<40&&b>=250&&d>=750&&d<1500);}
