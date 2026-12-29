// A thread that has small mappings from the pool computes on without a call, while another one gives advice about a range that also covers the
// page of books, and writes right up to it. What the first thread gets after that must be new: not its own block again, not the other's memory.
#include "own.h"
#include <setjmp.h>
#define P 4096ul
enum{ROUNDS=60,KEEP=40,BELOW=512,BESIDE=100,ASK=16};
static _Atomic int step;static char*a[KEEP],*below,*beside;
static void to(int s){while(step!=s);}
static char*map(unsigned long n){char*p=mmap(0,n*P,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);if(p==MAP_FAILED)_exit(3);return p;}
static void*other(void*x){(void)x;for(int r=0;r<ROUNDS;r++){to(1);
    char*lo=a[0],*hi=a[0];for(int i=1;i<KEEP;i++){if(a[i]<lo)lo=a[i];if(a[i]>hi)hi=a[i];}
    if(hi-lo<256*P)madvise(lo-P,hi-lo+2*P,MADV_DONTNEED);
    below=map(BELOW);for(int i=0;i<BELOW;i++)below[i*P]=1;   // upwards, so that what follows is mapped ahead
    beside=map(BESIDE);for(int i=0;i<BESIDE;i++)beside[i*P]=2;
    step=2;to(3);munmap(below,BELOW*P);munmap(beside,BESIDE*P);step=0;}
  return 0;}
static int in(char*p,unsigned long n,char*q,unsigned long m){return p<q+m*P&&q<p+n*P;}
// For `pk whose`. Every word of memory in use beside the victim is a mark that says whose it is.
#define PROCESS 0x5555aaaa11110000ul
#define MACHINE 0x7777bbbb22220000ul
#define VICTIM 0x3333cccc44440000ul
static sigjmp_buf J;static void segv(int s){siglongjmp(J,1);}
// machine SECONDS: fills memory, checks it, gives it back, in small and large pieces, and with children that end. Nobody else may write there.
static int marks(unsigned long mark,double secs){double e=now()+secs;long bad=0,n=0;unsigned s=1;
  while(now()<e){s=s*1103515245+12345;unsigned long k=(s>>16)%4?1+(s>>18)%16:200,w=k*P/8;unsigned long*p=(void*)map(k);
    for(unsigned long i=0;i<w;i++)bad+=p[i]!=0,p[i]=mark;
    if(!(n%64)){pid_t c=fork();if(!c){for(unsigned long i=0;i<w;i+=8)p[i]=mark;_exit(0);}reap(c);}
    for(unsigned long i=0;i<w;i++)bad+=p[i]!=mark;
    munmap(p,k*P);n++;}
  printf("marks: %ld pieces, %ld words of others\n",n,bad);return bad||n<100;}
// whose: takes all that the pool gives after it was wiped, whatever it is, reads it and writes to it. Beside it a process of its own machine uses memory.
static int whose(double secs){double e=now()+secs;long inuse=0,none=0,process=0,machine=0,rest=0,rounds=0;pid_t c=fork();if(!c){int r=marks(PROCESS,secs);fflush(stdout);_exit(r);}signal(SIGSEGV,segv);pthread_t t=go(other,0);
  for(int r=0;r<ROUNDS;r++){to(0);for(int i=0;i<KEEP;i++){a[i]=map(1);for(unsigned long j=0;j<P/8;j++)((unsigned long*)a[i])[j]=VICTIM;}
    step=1;to(2);char*volatile q[7];
    for(int k=0;k<7;k++)q[k]=map(ASK);
    for(volatile int k=0;k<7;k++){int hit=in(q[k],ASK,below,BELOW)||in(q[k],ASK,beside,BESIDE);for(int i=0;i<KEEP;i++)hit|=in(q[k],ASK,a[i],1);inuse+=hit;
      for(volatile unsigned long i=0;i<ASK;i++){if(sigsetjmp(J,1)){none++;continue;}
        for(unsigned long j=0;j<P/8;j++){volatile unsigned long*w=(void*)(q[k]+i*P);unsigned long v=w[j];
          if(v==PROCESS)process++;else if(v==MACHINE)machine++;else if(v&&v!=VICTIM&&v!=1&&v!=2)rest++;w[j]=VICTIM;}}}
    for(int k=0;k<7;k++)munmap(q[k],ASK*P);for(int i=0;i<KEEP;i++)munmap(a[i],P);step=3;rounds++;
    if(now()<e&&r==ROUNDS-1){pthread_join(t,0);step=0;t=go(other,0);r=-1;}}
  pthread_join(t,0);printf("whose: %ld rounds, memory in use %ld times, %ld pages that are not there, words of another process %ld, of another machine %ld, unknown %ld\n",rounds,inuse,none,process,machine,rest);
  return reap(c)||inuse||none||process||machine||rest;}
int main(int n,char**v){if(n>1&&!strcmp(v[1],"whose"))return whose(atof(v[2]));if(n>1)return marks(MACHINE,atof(v[2]));
  long again=0,others=0,old=0;pthread_t t=go(other,0);
  for(int r=0;r<ROUNDS;r++){to(0);for(int i=0;i<KEEP;i++)*(a[i]=map(1))=3;
    step=1;to(2);
    char*p=map(ASK);int bad=0;for(int i=0;i<KEEP;i++)if(in(p,ASK,a[i],1)){again++;bad=1;break;}
    if(in(p,ASK,below,BELOW)||in(p,ASK,beside,BESIDE)){others++;bad=1;}
    if(!bad)for(unsigned long i=0;i<ASK;i++){if(p[i*P])old++;p[i*P]=4;}
    munmap(p,ASK*P);for(int i=0;i<KEEP;i++)munmap(a[i],P);step=3;}
  pthread_join(t,0);
  CHECK(!again&&!others&&!old,"%d rounds: %ld times its own memory again, %ld times the other thread's, %ld pages not empty",ROUNDS,again,others,old);DONE();}
