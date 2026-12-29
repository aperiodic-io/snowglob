// Who gets the CPUs? Processes that only compute, beside others that try to get more than their share or that must be quick.
// Nothing here is judged by the clock on the wall, as the host may give its CPUs to others: a run ends when all have computed SECS on 4 CPUs together,
// and a timer is late by what the others computed since it was due.
// fair WAY: prints "computing: least L most M of the mean", in percent of what one of them would get, and what the others got.
#define _GNU_SOURCE
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/resource.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#define N 8                                     // computing processes, on 4 CPUs
#define SECS 3
typedef unsigned long u;
static u us(int c){struct timespec t;clock_gettime(c,&t);return t.tv_sec*1000000ul+t.tv_nsec/1000;}
// cpu: what each has computed so far. due: when the timer should wake its process, or 0. past: what each computed since then.
static struct{volatile u end,due,said,past[64],cpu[64];volatile long late[400],work[400];}*s;
#define MAP 9                                   // the descriptor of all this, for a program that takes over
#define SHARE() mmap(0,sizeof*s,3,MAP_SHARED,MAP,0)
static u sum(volatile u*x){u a=0;for(int i=0;i<64;i++)a+=x[i];return a;}
static int on(int me,u used){s->cpu[me]=used;return !s->end&&(sum(s->cpu)<SECS*4000000ul||!(s->end=1));}
static int up(const void*a,const void*b){long d=*(long*)a-*(long*)b;return (d>0)-(d<0);}
static void burn(u n){u e=us(CLOCK_PROCESS_CPUTIME_ID)+n;while(us(CLOCK_PROCESS_CPUTIME_ID)<e)for(volatile int i=0;i<2000;i++);}
static void more_since(int me){u a=us(CLOCK_PROCESS_CPUTIME_ID),d=s->due;burn(100);if(d&&d==s->due&&us(CLOCK_MONOTONIC)>=d)s->past[me]+=us(CLOCK_PROCESS_CPUTIME_ID)-a;}
static char*again[4]={"/proc/self/exe","swapped",0,0};
static void*next(void*a){execv(again[0],again);_exit(9);}
int main(int c,char**v){char*m=v[1];int more=0;
  if(!strcmp(m,"swapped")){s=SHARE();if(!on(N,us(CLOCK_PROCESS_CPUTIME_ID)))_exit(0);burn(1900);pthread_t t;pthread_create(&t,0,next,0);for(;;)pause();}
  dup2(memfd_create("s",0),MAP);ftruncate(MAP,sizeof*s);s=SHARE();
#define KID(i) if(!fork()){int me=(i);
#define DONE s->cpu[me]=us(CLOCK_PROCESS_CPUTIME_ID);_exit(0);}
#define ON on(me,us(CLOCK_PROCESS_CPUTIME_ID))
  for(int i=0;i<N;i++)KID(i)while(ON)more_since(me);DONE
  if(!strcmp(m,"cheat")){more=2;for(int i=0;i<more;i++)KID(N+i)while(ON){burn(1900);usleep(100);}DONE}   // asleep just before each slice ends
  if(!strcmp(m,"pairs")){more=8;for(int i=0;i<more;i+=2){int a[2],b[2];char x=0;pipe(a);pipe(b);        // each always wakes the other
    KID(N+i)while(ON){burn(20);write(a[1],&x,1);read(b[0],&x,1);}write(a[1],&x,1);DONE
    KID(N+i+1)while(ON){read(a[0],&x,1);burn(20);write(b[1],&x,1);}write(b[1],&x,1);DONE}}
  if(!strcmp(m,"spawn")){more=1;KID(N)struct rusage r;while(getrusage(RUSAGE_CHILDREN,&r),on(me,(r.ru_utime.tv_sec+r.ru_stime.tv_sec)*1000000+r.ru_utime.tv_usec+r.ru_stime.tv_usec)){int p[8];for(int i=0;i<8;i++)if(!(p[i]=fork())){burn(1000);__sync_fetch_and_add(&s->said,us(CLOCK_PROCESS_CPUTIME_ID));_exit(0);}while(wait(0)>0);}
    printf("short programs said %lu ms and we were told %lu; ",s->said/1000,s->cpu[me]/1000);fflush(stdout);_exit(0);}}   // new ones without end
  int swap=0;if(!strcmp(m,"swap")){more=1;if(!(swap=fork()))next(0);}   // a second thread takes the process over, again and again
  if(!strcmp(m,"timer")){more=1;for(int i=0;i<12;i++)KID(20+i)while(ON)more_since(me);DONE                     // 20 compute, and one has to be on time
    KID(N)int n=0;while(ON&&n<400){for(int i=0;i<64;i++)s->past[i]=0;u t=us(CLOCK_MONOTONIC);s->due=t+5000;usleep(5000);s->late[n]=us(CLOCK_MONOTONIC)-t-5000;s->due=0;s->work[n++]=sum(s->past)/4;}
      qsort((void*)s->late,n,8,up);qsort((void*)s->work,n,8,up);
      printf("others computed p50 %ld p99 %ld max %ld us on each CPU; by the clock p50 %ld p99 %ld us, of %d; ",s->work[n/2],s->work[n*99/100],s->work[n-1],s->late[n/2],s->late[n*99/100],n);fflush(stdout);DONE}
  struct rusage r;int p;while((p=wait4(-1,0,0,&r))>0)if(p==swap)s->cpu[N]=r.ru_utime.tv_sec*1000000+r.ru_utime.tv_usec;
  u all=0,min=~0ul,max=0,others=0;for(int i=0;i<N;i++){u x=s->cpu[i];all+=x;if(x<min)min=x;if(x>max)max=x;}
  for(int i=0;i<more;i++)if(s->cpu[N+i]>others)others=s->cpu[N+i];
  u whole=sum(s->cpu);
  printf("computing: least %lu most %lu, share %lu; the greediest of the others %lu; all %lu ms\n",min/1000,max/1000,whole/1000/(N+(strcmp(m,"timer")?more:12)),others/1000,whole/1000);return 0;}
