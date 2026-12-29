// mono SECONDS [old|raw]: does the monotonic clock, read without a call, ever go back? In one thread, and between two (B reads after it saw A's value).
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>
#include <unistd.h>
// The control: our clock page read as our vDSO did before, the counter first and the time that belongs to it later.
static int old;
// The counter itself, for looking at a host: ours is only as good as that, while Linux takes another clock where CPUs differ.
static int raw;
static long count(void){unsigned lo,hi;asm volatile("lfence\n rdtsc":"=a"(lo),"=d"(hi)::"memory");return (unsigned long)hi<<32|lo;}
#define CTL ((volatile const unsigned long*)(0x710000000000+256))
static long torn(void){unsigned lo,hi;asm volatile("lfence\n rdtsc":"=a"(lo),"=d"(hi));unsigned long t=(unsigned long)hi<<32|lo;return CTL[1]+(unsigned long)((unsigned __int128)(t-CTL[0])*CTL[2]>>32);}
static long now(void){if(raw)return count();if(old)return torn();struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec*1000000000l+t.tv_nsec;}
static volatile int halt;static long last,across,worst2;
static void*other(void*x){while(!halt)__atomic_store_n(&last,now(),__ATOMIC_RELEASE);return 0;}
int main(int c,char**a){old=c>2&&*a[2]=='o';raw=c>2&&*a[2]=='r';double s=c>1?atof(a[1]):2;pthread_t t;pthread_create(&t,0,other,0);long e=now()+(long)(s*1e9),l=0,n=0,back=0,worst=0,x=0;int k=0;
  while(raw?n<(long)(s*1e7):x<e){long y=__atomic_load_n(&last,__ATOMIC_ACQUIRE);x=now();if(x<l){back++;if(l-x>worst)worst=l-x;}if(x<y){across++;if(y-x>worst2)worst2=y-x;}l=x;n++;if(n%50000==0)getppid();}
  halt=1;pthread_join(t,0);const char*u=raw?"cycles":"ns";printf("%s mono%s: %ld reads, %ld times back, at most %ld %s; between threads %ld times, at most %ld %s\n",back||across?"WRONG":"ok",raw?" (counter)":"",n,back,worst,u,across,worst2,u);return back||across;}
