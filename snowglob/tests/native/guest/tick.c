// tick idle SECS: four threads that do a little work every 10 ms.  tick pong SECS: two pairs of processes that wake each other over pipes.
// tick work SECS: one thread that only computes. Prints how many rounds, and for idle the mean delay of a wake in us.
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
static double end;static long*n,*late;
static double now(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec+t.tv_nsec/1e9;}
static void spin(int k){for(volatile int i=0;i<k;i++);}
static void*idle(void*x){double t=now();while((t+=.01)<end){double d=t-now();if(d>0)usleep(d*1e6);__sync_fetch_and_add(late,(long)((now()-t)*1e6));spin(20000);__sync_fetch_and_add(n,1);}return 0;}
int main(int c,char**v){n=mmap(0,4096,3,MAP_SHARED|MAP_ANONYMOUS,-1,0);late=n+8;end=now()+atof(v[2]);
  if(*v[1]=='i'){pthread_t t[4];for(int i=0;i<4;i++)pthread_create(&t[i],0,idle,0);for(int i=0;i<4;i++)pthread_join(t[i],0);}
  else if(*v[1]=='w')while(now()<end){spin(100000);++*n;}
  else{for(int i=0;i<2;i++){int a[2],b[2];char x=0;pipe(a);pipe(b);if(!fork()){close(a[1]);close(b[0]);while(read(a[0],&x,1)==1){spin(2000);write(b[1],&x,1);}_exit(0);}
      if(!fork()){close(a[0]);close(b[1]);while(now()<end){write(a[1],&x,1);spin(2000);read(b[0],&x,1);__sync_fetch_and_add(n,1);}_exit(0);}close(a[0]);close(a[1]);close(b[0]);close(b[1]);}
    while(wait(0)>0);}
  printf("%ld %ld\n",*n,*n?*late/ *n:0);return 0;}
