// signals to threads running on other CPUs: general, SSE, AVX and x87 registers and flags survive; every queued signal arrives once
#include "own.h"
#include <immintrin.h>
#define N 4
static _Atomic long got[N],bad,laps;static _Atomic int stop;static __thread int me=-1;static pid_t tids[N];
__attribute__((target("avx"))) static void h(int s,siginfo_t*i,void*u){if(me>=0)got[me]++;_mm256_zeroall();__m256 x=_mm256_set1_ps(3.5f);asm volatile("fninit\n fldpi\n vaddps %0,%0,%%ymm7\n std\n cld":: "x"(x):"xmm7","cc","rax","rbx","rcx","rdx","rsi","rdi","r8","r9","r10","r11","r12","r13","r14","r15");}
__attribute__((target("avx"))) static void*w(void*a){me=(long)a;tids[me]=gettid();unsigned long s[4]={me*0x1111111111111111ul+1,~(unsigned long)me,me+7,me*3},o[4],r[6];long double p;
 while(!stop){laps++;
  asm volatile("vmovdqu %2,%%ymm5\n vmovdqu %2,%%ymm15\n fninit\n fld1\n fldl2t\n mov $0x1234567,%%r8\n mov $0x89abcde,%%r12\n mov %3,%%r15\n mov %3,%%rcx\n mov $20000,%%eax\n stc\n1: lea -1(%%rax),%%eax\n inc %%r8\n dec %%r8\n bt $0,%%rcx\n jecxz 2f\n2: test %%eax,%%eax\n jnz 1b\n vpxor %%ymm15,%%ymm5,%%ymm5\n vmovdqu %%ymm5,%0\n fstpt %4\n fstp %%st(0)\n mov %%r8,%1\n mov %%r12,8+%1\n mov %%r15,16+%1\n mov %%rcx,24+%1"
   :"=m"(o),"=m"(r):"m"(s),"r"((unsigned long)me*77+5),"m"(p):"rax","rcx","r8","r12","r15","cc","xmm5","xmm15","st","st(1)");
  if(o[0]|o[1]|o[2]|o[3]||r[0]!=0x1234567||r[1]!=0x89abcde||r[2]!=me*77+5||r[3]!=me*77+5||p<3.3219280948L||p>3.3219280949L)bad++;}
 return 0;}
int main(){on(SIGRTMIN,h,SA_RESTART);on(SIGUSR1,h,SA_RESTART);pthread_t t[N];for(long i=0;i<N;i++)t[i]=go(w,(void*)i);while(laps<50||!tids[0]||!tids[1]||!tids[2]||!tids[3]);
 long sent[N]={0},full=0;double e=now()+2;for(long k=0;now()<e;k++){int i=k%N;union sigval v={.sival_int=k};int r=pthread_sigqueue(t[i],SIGRTMIN,v);if(!r)sent[i]++;else full++;if(k%64==0)sched_yield();}
 long s=0,g;for(int i=0;i<N;i++)s+=sent[i];e=now()+5;do{ms(20);g=0;for(int i=0;i<N;i++)g+=got[i];}while(g<s&&now()<e);stop=1;for(int i=0;i<N;i++)pthread_join(t[i],0);
 CHECK(bad==0,"%ld laps with wrong registers",bad);CHECK(s==g,"sent %ld got %ld",s,g);CHECK(s>1000,"sent %ld",s);DONE();}
