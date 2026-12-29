// fresh SECONDS: memory that nobody wrote reads as zeroes, whoever had the frames before, and keeps what is written, through forks, unmaps, madvise, mprotect,
//   reads before writes and system calls that fill it. Processes that dirty memory and give it back run beside it.
// fresh stale: a page of the pool that our kernel has read is given a new frame when the pool is opened again after a fork; what our kernel reads then must be new.
#define _GNU_SOURCE
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#include <fcntl.h>
#include <sys/prctl.h>
#define PG 4096ul
#define DIRT 0xdeadbeefcafef00dul
typedef unsigned long u;
static double now(){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec+t.tv_nsec/1e9;}
static double end;static u bad,pages,forks_,maps;
static u rnd(u*s){*s^=*s<<13;*s^=*s>>7;*s^=*s<<17;return *s;}
struct area{char*p;u n;u*want;};   // want[i]: first word of page i, 0 if never written
static void check(struct area*a,u i){u*q=(u*)(a->p+i*PG);
  if(q[0]!=a->want[i]||q[511]!=a->want[i]||q[(i*37)%510+1]!=0){__atomic_fetch_add(&bad,1,5);if(bad<4)fprintf(stderr,"page %lu of %lu: %lx %lx %lx, not %lx\n",i,a->n,q[0],q[511],q[(i*37)%510+1],a->want[i]);}
  __atomic_fetch_add(&pages,1,5);}
static void put(struct area*a,u i,u v){u*q=(u*)(a->p+i*PG);q[0]=q[511]=a->want[i]=v;}
static int zero=-1;
static void*work(void*arg){u s=(u)arg*0x9e3779b97f4a7c15ul+getpid();enum{K=12};struct area a[K]={0};int leaf=(u)arg>=100;
  while(now()<end){struct area*x=&a[rnd(&s)%K];
    if(!x->p){static const u sizes[]={1,2,9,16,17,60,128,512,700,3000};x->n=sizes[rnd(&s)%10];x->p=mmap(0,x->n*PG,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);if(x->p==MAP_FAILED){perror("mmap");exit(5);}x->want=calloc(x->n,8);__atomic_fetch_add(&maps,1,5);}
    for(int k=0;k<20;k++){u i=rnd(&s)%x->n;switch(rnd(&s)%4){case 0:case 1:check(x,i);break;default:check(x,i);put(x,i,rnd(&s)|1);}}
    switch(rnd(&s)%24){
    case 0:for(u i=0;i<x->n;i++)check(x,i);munmap(x->p,x->n*PG);free(x->want);x->p=0;break;
    case 1:{u i=rnd(&s)%x->n,n=rnd(&s)%(x->n-i)+1;madvise(x->p+i*PG,n*PG,MADV_DONTNEED);memset(x->want+i,0,n*8);}break;
    case 2:{u i=rnd(&s)%x->n,n=rnd(&s)%(x->n-i)+1;mprotect(x->p+i*PG,n*PG,1);check(x,i);mprotect(x->p+i*PG,n*PG,3);}break;
    case 3:{u i=rnd(&s)%x->n;if(read(zero,x->p+i*PG,PG)==(long)PG)x->want[i]=0;check(x,i);}break;
    case 4:if(!leaf&&rnd(&s)%6==0){__atomic_fetch_add(&forks_,1,5);int p=fork();
        if(!p){u b0=bad;for(int j=0;j<K;j++)for(u i=0;a[j].p&&i<a[j].n;i+=1+rnd(&s)%9){check(&a[j],i);if(rnd(&s)%3==0){put(&a[j],i,rnd(&s)|1);check(&a[j],i);}}
          for(int j=0;j<60;j++){u*q=mmap(0,PG*3,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);if(q[0]|q[1023]|q[1535])bad++;q[0]=q[1023]=DIRT;}
          _exit(bad!=b0);}
        int st;waitpid(p,&st,0);if(st){__atomic_fetch_add(&bad,1,5);fprintf(stderr,"child: status %x\n",st);}}break;}
  }
  for(int j=0;j<K;j++)for(u i=0;a[j].p&&i<a[j].n;i++)check(&a[j],i);
  return 0;}
// Fills memory with the word that nobody else may see, and ends: its frames go to others.
static void dirt(){for(;;){int p=fork();if(!p){u n=2000+getpid()%6000;u*q=mmap(0,n*PG,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);for(u i=0;i<n*512;i++)q[i]=DIRT;_exit(0);}waitpid(p,0,0);}}
static int stale(){enum{N=40};char*k[N];int f[2];char r[8];
  for(int i=0;i<N*4;i++){k[i%N]=mmap(0,PG,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);if(i>=N*3)strcpy(k[i%N],"old");}
  int wrong=0;for(int t=0;t<20;t++){int p=fork();if(!p){pipe(f);int w=0;
      for(int i=0;i<N;i++){write(f[1],k[i],4);read(f[0],r,4);}
      for(int i=0;i<200;i++)mmap(0,PG,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);
      for(int i=0;i<N;i++){strcpy(k[i],"new");write(f[1],k[i],4);read(f[0],r,4);w+=strcmp(r,"new")!=0;}
      _exit(w);}
    int st;waitpid(p,&st,0);wrong+=st>>8|st&127;}
  if(wrong)printf("WRONG stale: %d pages read as they were before\n",wrong);else puts("ok stale");return wrong!=0;}
int main(int c,char**v){setvbuf(stdout,0,_IOLBF,0);if(!strcmp(v[1],"stale"))return stale();
  end=now()+atoi(v[1]);zero=open("/bin/busybox",0);char*z=calloc(1,PG);int mf=memfd_create("z",0);ftruncate(mf,1<<30);zero=mf;
  int d[2];for(int i=0;i<2;i++)if(!(d[i]=fork())){prctl(1,9);dirt();}
  pthread_t t[8];for(u i=0;i<3;i++)pthread_create(&t[i],0,work,(void*)(i+1));for(int i=0;i<3;i++)pthread_join(t[i],0);
  for(int i=0;i<2;i++)kill(d[i],9);
  printf("%s fresh: %lu pages looked at, %lu maps, %lu forks, %lu wrong\n",bad?"WRONG":"ok",pages,maps,forks_,bad);return bad!=0;}
