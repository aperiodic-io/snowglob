// Small mappings, see pool.c, while another thread says something about a range that also covers the page of books. A thread that is at work in
// the pool at this moment, or was stopped in it, must not take wiped books for open ones: it would get memory that isn't mapped, or is in use.
#include "own.h"
#define P 4096ul
static _Atomic int stop;static char*_Atomic stack[2];static _Atomic long rounds,bad,foreign;
static void*churn(void*x){unsigned s=(long)x*77+1;char here;stack[(long)x]=&here;
  while(!stop){s=s*1103515245+12345;unsigned long n=1+(s>>16)%16;char*p=mmap(0,n*P,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);
    if(p==MAP_FAILED){bad++;break;}
    // It is there, new, and nobody else's. The other thread may wipe it at any time, so our own mark may be gone, but no other may stand there.
    char me=(long)x+101;
    for(unsigned long i=0;i<n;i++){volatile char*q=p+i*P;if(*q)foreign++;*q=me;}
    for(unsigned long i=0;i<n;i++){char c=*(volatile char*)(p+i*P);if(c&&c!=me)foreign++;}
    munmap(p,n*P);rounds++;}
  return 0;}
int main(void){enum{N=60};static char*a[N];pthread_t t[2];
  for(long i=0;i<2;i++)t[i]=go(churn,(void*)i);
  long wide=0;double e=now()+5;
  while(now()<e){char*lo=(char*)-1,*hi=0;
    for(int i=0;i<N;i++){a[i]=mmap(0,P,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);if(a[i]<lo)lo=a[i];if(a[i]>hi)hi=a[i];}
    // Small mappings may lie on both sides of a thread's stack. Who wipes that kills the thread, on Linux too.
    int over=0;for(int i=0;i<2;i++)over|=!stack[i]||stack[i]>=lo-P&&stack[i]<hi+P;
    if(!over&&hi-lo<4096*P){madvise(lo-P,hi-lo+2*P,wide&1?MADV_FREE:MADV_DONTNEED);wide++;}
    for(int i=0;i<N;i++)*(long*)a[i]=i+1;
    for(int i=0;i<N;i++)for(int j=0;j<i;j++)if(a[i]==a[j])bad++;
    for(int i=0;i<N;i++)munmap(a[i],P);}
  stop=1;for(int i=0;i<2;i++)pthread_join(t[i],0);
  CHECK(!bad&&!foreign&&wide>50&&rounds>500,"%ld wrong, %ld pages with what others wrote, %ld wide, %ld rounds",bad,foreign,wide,rounds);DONE();}
