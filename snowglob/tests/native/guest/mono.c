// mono SECONDS [old|raw|pairs|forks]: does the monotonic clock, read without a call, ever go back? In one thread, and between two (B reads after it saw A's value).
// forks: the other one is a process, which hands its reads on through shared memory. tamper: the other one writes the word that the
// processes of the machine share for their clock (vdso/amd64.c) instead, 0 and 10 s ahead in turn: no read may take that.
// pairs: the counter between each two CPUs that we may run on, the threads pinned to them, so long each: threads that Linux places
// as it likes may never be on the two whose counters differ.
#define _GNU_SOURCE
#include <sched.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/mman.h>
#include <sys/wait.h>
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
static volatile int halt;static long last,across,worst2;static long*lp=&last;static volatile int*hp=&halt;
static void*other(void*x){while(!*hp)__atomic_store_n(lp,now(),__ATOMIC_RELEASE);return 0;}
static long far;static void*tamper(void*x){volatile long*w=(long*)0x6fffffffc000;while(!halt){*w=0;*w=far;}return 0;}
static void pin(int cpu){cpu_set_t s;CPU_ZERO(&s);CPU_SET(cpu,&s);sched_setaffinity(0,sizeof s,&s);}
static int to;static void*pinned(void*x){pin(to);while(!halt)__atomic_store_n(&last,count(),__ATOMIC_RELEASE);return 0;}
static int pairs(double s){cpu_set_t all;sched_getaffinity(0,sizeof all,&all);long bad=0,worst=0,k=0;
  for(int i=0;i<CPU_SETSIZE;i++)for(int j=0;j<CPU_SETSIZE;j++){if(i==j||!CPU_ISSET(i,&all)||!CPU_ISSET(j,&all))continue;
    pthread_t t;halt=0;last=0;to=j;pin(i);pthread_create(&t,0,pinned,0);long n=0,back=0;
    while(n<(long)(s*1e7)){long y=__atomic_load_n(&last,__ATOMIC_ACQUIRE),x=count();if(x<y){back++;if(y-x>worst)worst=y-x;}n++;}
    halt=1;pthread_join(t,0);k++;if(back){bad++;printf("CPU %d after CPU %d: %ld times back; ",i,j,back);}}
  printf("%s mono (pairs): %ld pairs of CPUs, %ld with the counter back, at most %ld cycles\n",bad?"WRONG":"ok",k,bad,worst);return bad!=0;}
int main(int c,char**a){if(c>2&&*a[2]=='p')return pairs(c>1?atof(a[1]):0.1);old=c>2&&*a[2]=='o';raw=c>2&&*a[2]=='r';int forks=c>2&&*a[2]=='f',bad=c>2&&*a[2]=='t';double s=c>1?atof(a[1]):2;pthread_t t;pid_t kid=0;
  if(forks){long*sh=mmap(0,4096,PROT_READ|PROT_WRITE,MAP_SHARED|MAP_ANONYMOUS,-1,0);if(sh==MAP_FAILED)return 2;lp=sh;hp=(volatile int*)(sh+1);
    if(!(kid=fork())){other(0);_exit(0);}if(kid<0)return 2;}else if(bad){far=now()+10000000000l;pthread_create(&t,0,tamper,0);}else pthread_create(&t,0,other,0);long e=now()+(long)(s*1e9),l=0,n=0,back=0,worst=0,x=0,jumps=0;int k=0;
  while(raw?n<(long)(s*1e7):x<e){long y=__atomic_load_n(lp,__ATOMIC_ACQUIRE);x=now();if(bad&&l&&x-l>500000000)jumps++;if(x<l){back++;if(l-x>worst)worst=l-x;}if(x<y){across++;if(y-x>worst2)worst2=y-x;}l=x;n++;if(n%50000==0)getppid();}
  *hp=1;if(forks)waitpid(kid,0,0);else pthread_join(t,0);const char*u=raw?"cycles":"ns";printf("%s mono%s: %ld reads, %ld times back, at most %ld %s; between %s %ld times, at most %ld %s",back||across||jumps?"WRONG":"ok",raw?" (counter)":"",n,back,worst,u,forks?"processes":"threads",across,worst2,u);
  if(bad)printf("; %ld times more than 0.5 s on",jumps);
  printf("\n");return back||across||jumps;}
