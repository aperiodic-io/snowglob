// changes of mappings while other threads use them: when the call has returned, every thread sees the new state
#include "own.h"
#include <setjmp.h>
static char*volatile p;static _Atomic int stop,gen,ack[3];static _Atomic long faults,bad;static __thread sigjmp_buf jb;
static void h(int s,siginfo_t*i,void*c){faults++;siglongjmp(jb,1);}
static _Atomic int mode;
// mode 1: reads must give the value of this generation. mode 2: writes must fault. mode 3: any access must fault.
static void*w(void*a){int me=(long)a;while(!stop){int g=gen,m=mode;if(m){int f=0;int x=0;if(sigsetjmp(jb,1))f=1;else{if(m==2)p[64*me+64]=1;else x=p[0];}if(m==1&&(f||(char)x!=(char)(g*7+1)))bad++;if(m>=2&&!f)bad++;}else{if(!sigsetjmp(jb,1)){for(int k=0;k<200;k++){asm volatile(""::"r"(p[64*me+64]));p[64*me+64]=0;}}}ack[me]=g*4+m;}return 0;}
static void phase(int g,int m){gen=g;mode=m;for(int i=0;i<3;i++)while(ack[i]!=g*4+m)sched_yield();}
int main(){on(SIGSEGV,h,SA_NODEFER);on(SIGBUS,h,SA_NODEFER);p=mmap(0,65536,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);pthread_t t[3];for(long i=0;i<3;i++)t[i]=go(w,(void*)i);
 const char*n[]={"munmap and mmap at the same place","mprotect to read-only","mprotect to nothing","munmap","MADV_DONTNEED","mapping over it","mremap away"};int f=open("remap.f",O_RDWR|O_CREAT|O_TRUNC,0600);
 for(int k=0;k<7;k++){bad=faults=0;int r=0;double e=now()+1;for(;now()<e;r++){int g=(gen+1)%1000000;mode=0;phase(g,0);ms(.02);
   switch(k){case 0:munmap(p,65536);SYS(mmap(p,65536,3,MAP_PRIVATE|MAP_ANONYMOUS|MAP_FIXED,-1,0));p[0]=g*7+1;phase(g,1);break;
    case 1:p[0]=1;SYS(mprotect(p,65536,1));phase(g,2);phase(g,0);SYS(mprotect(p,65536,3));break;
    case 2:SYS(mprotect(p,65536,0));phase(g,3);phase(g,0);SYS(mprotect(p,65536,3));break;
    case 3:munmap(p,65536);phase(g,3);phase(g,0);SYS(mmap(p,65536,3,MAP_PRIVATE|MAP_ANONYMOUS|MAP_FIXED,-1,0));break;
    case 4:p[0]=9;madvise(p,65536,MADV_DONTNEED);if(p[0]!=0)bad++;p[0]=g*7+1;phase(g,1);break;
    case 5:{char b=g*7+1;pwrite(f,&b,1,0);ftruncate(f,65536);SYS(mmap(p,65536,3,MAP_SHARED|MAP_FIXED,f,0));phase(g,1);phase(g,0);SYS(mmap(p,65536,3,MAP_PRIVATE|MAP_ANONYMOUS|MAP_FIXED,-1,0));break;}
    case 6:{p[0]=g*7+1;char*q=mremap(p,65536,65536,MREMAP_MAYMOVE|MREMAP_FIXED,(char*)0x500000000000);if(q==MAP_FAILED)q=mremap(p,65536,65536,MREMAP_MAYMOVE|MREMAP_FIXED,(char*)0x2000000000);if(q==MAP_FAILED||q[0]!=(char)(g*7+1)){bad++;}phase(g,3);phase(g,0);if(q!=MAP_FAILED)munmap(q,65536);SYS(mmap(p,65536,3,MAP_PRIVATE|MAP_ANONYMOUS|MAP_FIXED,-1,0));break;}}}
  CHECK(!bad,"%s: %ld wrong in %d rounds",n[k],bad,r);}
 stop=1;for(int i=0;i<3;i++)pthread_join(t[i],0);DONE();}
