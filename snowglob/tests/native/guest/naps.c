#define _GNU_SOURCE
// naps SECONDS: processes that sleep most of the time and change memory in between, each for itself and all of them in shared and in file
// memory. After every sleep each looks at all it has. For a machine that gives its processes back at every sleep and gets one ready for
// whoever wakes next: what that one sees must be what is there now, not what was there when it was prepared.
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#define N 64                                  // pages of each kind
#define P 4
typedef unsigned long u;
static double now(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec+t.tv_nsec/1e9;}
static u r;static u rnd(void){r^=r<<13;r^=r>>7;r^=r<<17;return r;}
struct all{volatile u want[P][N],file[N],naps,bad;}*s;           // what must be there; only the owner writes want[me], file[] under turn
int main(int c,char**a){
  double end=now()+atof(a[1]);char nm[32];sprintf(nm,"/tmp/naps%d",getpid());int f=open(nm,O_RDWR|O_CREAT|O_TRUNC,0600);ftruncate(f,N*4096);
  s=mmap(0,sizeof*s,3,MAP_SHARED|MAP_ANONYMOUS,-1,0);u*sh=mmap(0,N*4096,3,MAP_SHARED,f,0);
  for(int me=0;me<P;me++)if(!fork()){
    r=me*7919+getpid()*0x9e3779b9ul+1;u*mine=mmap(0,N*4096,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0),have[N]={0},*ro=mmap(0,N*4096,1,MAP_SHARED,f,0);
    while(now()<end){
      // Each works in its own quarter of the file, by its mapping or by write; all read all of it.
      for(int k=0;k<6;k++){int i=rnd()%N,q=me*(N/P)+rnd()%(N/P);u v=rnd()|1;
        switch(rnd()%6){case 0:case 1:mine[i*512]=have[i]=v;break;
          case 2:madvise(mine+i*512,4096,MADV_DONTNEED);have[i]=0;break;
          case 3:sh[q*512]=v;__sync_synchronize();s->file[q]=v;break;
          case 4:pwrite(f,&v,8,q*4096);s->file[q]=v;break;
          case 5:{int p=fork();if(!p){mine[i*512]=~v;_exit(0);}waitpid(p,0,0);u*n=mremap(mine,N*4096,N*4096,MREMAP_MAYMOVE|MREMAP_FIXED,mmap(0,N*4096,0,MAP_PRIVATE|MAP_ANONYMOUS,-1,0));if(n!=MAP_FAILED)mine=n;}}}
      usleep(6000+rnd()%9000);__sync_fetch_and_add(&s->naps,1);
      for(int i=0;i<N;i++)if(mine[i*512]!=have[i]){__sync_fetch_and_add(&s->bad,1);have[i]=mine[i*512];}
      for(int i=0;i<N;i++){u x,y,z,w;int n=0;                     // the owner may be changing it: only a value that stays wrong is wrong
        do{w=s->file[i];x=sh[i*512];y=ro[i*512];pread(f,&z,8,i*4096);}while((x!=w||y!=w||z!=w)&&++n<2000);
        if(n>=2000)__sync_fetch_and_add(&s->bad,1);}
    }_exit(0);}
  int st,died=0;while(wait(&st)>0)died+=st!=0;unlink(nm);
  printf("%s naps: %lu sleeps, %lu wrong, %d of %d died\n",s->bad||died?"WRONG":s->naps<50?"not enough samples":"ok",s->naps,s->bad,died,P);return s->bad||died;}
