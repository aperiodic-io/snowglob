// a thread's own state: vector registers over fork, signals, switches; code that is written while others run it; rounding modes
#include "own.h"
#include <immintrin.h>
#include <fenv.h>
static _Atomic int bad,stop;static _Atomic long laps;
__attribute__((target("avx2")))static void*vec(void*a){long id=(long)a;__m256i v=_mm256_set1_epi64x(id*0x0101010101010101l);fesetround(id%2?FE_UPWARD:FE_DOWNWARD);while(!stop){__m256i r0=v,r1=v,r2=v;asm volatile("mov $24,%%eax;syscall;pause":"+x"(r0),"+x"(r1),"+x"(r2)::"rax","rcx","r11","memory");for(volatile int i=0;i<200;i++);__m256i c=_mm256_and_si256(_mm256_cmpeq_epi8(r0,v),_mm256_and_si256(_mm256_cmpeq_epi8(r1,v),_mm256_cmpeq_epi8(r2,v)));if(_mm256_movemask_epi8(c)!=-1)bad++;if(fegetround()!=(id%2?FE_UPWARD:FE_DOWNWARD))bad+=1000;laps++;}return 0;}
__attribute__((target("avx2")))static void h(int s,siginfo_t*i,void*c){__m256i z=_mm256_set1_epi8(0x5a);asm volatile("vmovdqa %0,%%ymm15;vmovdqa %0,%%ymm0;vmovdqa %0,%%ymm7"::"x"(z):"xmm15","xmm0","xmm7");fesetround(FE_TOWARDZERO);}
typedef int(*fn)(void);static char*code;static _Atomic int ver;static void put(int v){char b[6]={0xb8};memcpy(b+1,&v,4);b[5]=(char)0xc3;memcpy(code,b,6);}
static void*jit(void*a){while(!stop){int lo=ver,g=((fn)code)();int hi=ver;if(g<lo||g>hi+1)bad++;laps++;}return 0;}
int main(){on(SIGUSR1,h,0);
 {pthread_t t[8];for(long i=0;i<8;i++)t[i]=go(vec,(void*)(i+1));double e=now()+.5;while(now()<e){for(int i=0;i<8;i++)pthread_kill(t[i],SIGUSR1);usleep(200);}stop=1;for(int i=0;i<8;i++)pthread_join(t[i],0);CHECK(!bad,"vector registers and rounding of 8 threads: %d wrong in %ld laps",bad,laps);}
 {bad=0;fesetround(FE_UPWARD);pid_t p=fork();if(!p)_exit(fegetround()!=FE_UPWARD);CHECK(reap(p)==0,"fork keeps the rounding mode");fesetround(FE_TONEAREST);}
 {code=mmap(0,4096,7,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);CHECK(code!=MAP_FAILED);put(0);stop=0;laps=0;pthread_t t[2];for(int i=0;i<2;i++)t[i]=go(jit,0);for(int i=1;i<3000;i++){__atomic_store_n((int*)(code+1),i,5);ver=i;if(i%16==0)usleep(20);}stop=1;for(int i=0;i<2;i++)pthread_join(t[i],0);CHECK(!bad,"code changed while 2 threads run it: %d wrong in %ld",bad,laps);}
 {int e=0;for(int i=0;i<1500;i++){mprotect(code,4096,3);put(i);mprotect(code,4096,5);if(((fn)code)()!=i)e++;}CHECK(!e,"write, protect, run: %d wrong",e);}
 {int f=SYS(memfd_create("j",0));ftruncate(f,4096);char*w=mmap(0,4096,3,MAP_SHARED,f,0),*x=mmap(0,4096,5,MAP_SHARED,f,0);code=w;int e=0;for(int i=0;i<1500;i++){put(i);if(((fn)x)()!=i)e++;}CHECK(!e,"one page mapped twice, for writing and for running: %d wrong",e);}
 {int e=0;for(int i=0;i<300;i++){char*c=mmap(0,4096,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);code=c;put(i);mprotect(c,4096,5);pid_t p=fork();if(!p)_exit(((fn)c)()!=i);if(((fn)c)()!=i)e++;e+=reap(p)!=0;munmap(c,4096);}CHECK(!e,"new code in new pages, also in a child: %d wrong",e);}
 DONE();}
