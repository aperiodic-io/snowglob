// futex same: what single calls return, compared with Linux (futex.txt). futex race SECS: threads that take turns with a lock, pass a ball, and
// wait for a change with requeue; a wake that is lost stops them, and somebody who only gets no turn goes on when the others pause.
// futex filter: once a filter (seccomp) is there, no thread gets an answer without it.
#define _GNU_SOURCE
#include <errno.h>
#include <linux/audit.h>
#include <linux/filter.h>
#include <linux/futex.h>
#include <linux/seccomp.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/prctl.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#define P FUTEX_PRIVATE_FLAG
typedef _Atomic unsigned word;
static long f(void*a,long op,long v,void*t,void*b,long v3){long r;register long r10 asm("r10")=(long)t,r8 asm("r8")=(long)b,r9 asm("r9")=v3;asm volatile("syscall":"=a"(r):"a"(202L),"D"(a),"S"(op),"d"(v),"r"(r10),"r"(r8),"r"(r9):"rcx","r11","memory");return r;}
static void lock(word*l){unsigned c=0;if(__atomic_compare_exchange_n((unsigned*)l,&c,1,0,5,5))return;if(c!=2)c=atomic_exchange(l,2);while(c){f(l,FUTEX_WAIT|P,2,0,0,0);c=atomic_exchange(l,2);}}
static void unlock(word*l){if(atomic_exchange(l,0)==2)f(l,FUTEX_WAKE|P,1,0,0,0);}
static word rest;static void breath(void){while(rest)usleep(1000);}
static word m,turn[4],cond,cm,quit;static volatile long done[12],shared,cs;
static void*locker(void*x){long i=(long)x;while(!quit){breath();lock(&m);long s=shared;for(volatile int k=0;k<(i*7+s)%60;k++);shared=s+1;unlock(&m);done[i]++;}return 0;}
// Two that pass a ball: each waits for its turn and gives it to the other.
static void*ball(void*x){long i=(long)x,o=i^1;while(!quit){breath();while(!turn[i]){if(quit)return 0;f(&turn[i],FUTEX_WAIT|P,0,0,0,0);}turn[i]=0;done[4+i]++;for(volatile int k=0;k<done[4+i]%50;k++);turn[o]=1;f(&turn[o],FUTEX_WAKE|P,1,0,0,0);}return 0;}
// Waits for a change of cond; whoever changes it wakes one and moves the others to the lock.
static void*waiter(void*x){long i=(long)x;while(!quit){lock(&cm);unsigned c=cond;unlock(&cm);f(&cond,FUTEX_WAIT|P,c,0,0,0);
  while(atomic_exchange(&cm,2))f(&cm,FUTEX_WAIT|P,2,0,0,0);cs++;done[8+i]++;unlock(&cm);}return 0;}
static void*changer(void*x){while(!quit){breath();lock(&cm);cond++;unsigned c=cond;atomic_exchange(&cm,2);f(&cond,FUTEX_CMP_REQUEUE|P,1,(void*)100,&cm,c);unlock(&cm);done[11]++;}return 0;}
static int race(int secs){pthread_t t;turn[0]=turn[2]=1;
  for(long i=0;i<4;i++){pthread_create(&t,0,locker,(void*)i);pthread_create(&t,0,ball,(void*)i);}
  for(long i=0;i<3;i++)pthread_create(&t,0,waiter,(void*)i);pthread_create(&t,0,changer,0);
  long old[12]={0},still[12]={0};for(int s=0;s<secs*4;s++){usleep(250000);for(int i=0;i<12;i++){still[i]=done[i]==old[i]?still[i]+1:0;old[i]=done[i];
    // Whoever does nothing for 5 s waits for a wake that got lost.
    if(still[i]==20){printf("WRONG futex: thread %d of 12 stands still after %ld rounds; all:",i,done[i]);for(i=0;i<12;i++)printf(" %ld%s",done[i],still[i]?"*":"");rest=1;long was[12];for(i=0;i<12;i++)was[i]=done[i];usleep(1000000);printf("; the others pause, then:");for(i=0;i<12;i++)printf(" +%ld",done[i]-was[i]);printf("; words %u %u %u\n",m,cm,cond);return 1;}}}
  long n=0;for(int i=0;i<12;i++)n+=old[i];lock(&m);long l=0;for(int i=0;i<4;i++)l+=done[i];int bad=shared-l>4||l>shared;  // each may have left the lock and not counted it yet
  printf("%s futex race: %ld rounds; with the lock %ld, the ball %ld, after a change %ld of %ld\n",bad?"WRONG":"ok",n,l,old[4]+old[6],old[8]+old[9]+old[10],old[11]);return bad;}
#define S(...) printf("%s: %ld\n",#__VA_ARGS__,(long)f(__VA_ARGS__))
static word w=5;
static void*sleeper(void*x){return (void*)f(&w,FUTEX_WAIT|P,5,0,0,0);}
static int same(void){char*gone=mmap(0,8192,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0),*none=mmap(0,4096,0,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);munmap(gone+4096,4096);void*bad=gone+4096,*odd=(char*)&w+2,*high=(void*)0xffff800000000000;
  struct timespec neg={-1,0},big={0,2000000000},soon={0,1000000};
#define BOTH(x) S(x,FUTEX_WAKE,1,0,0,0);S(x,FUTEX_WAKE|P,1,0,0,0);S(x,FUTEX_WAKE|P,0,0,0,0);S(x,FUTEX_WAKE|P,-1,0,0,0);S(x,FUTEX_WAIT|P,4,0,0,0);S(x,FUTEX_WAIT|P,4,&neg,0,0);S(x,FUTEX_WAIT|P,4,&big,0,0);S(x,FUTEX_WAIT|P,4,&soon,0,0);S(x,FUTEX_WAIT|P,4,bad,0,0);\
  S(x,FUTEX_WAKE_BITSET|P,1,0,0,0);S(x,FUTEX_WAKE_BITSET|P,1,0,0,1);S(x,FUTEX_WAIT_BITSET|P,4,0,0,0);S(x,FUTEX_WAIT|P|FUTEX_CLOCK_REALTIME,4,0,0,0)
  puts("a word");BOTH(&w);S(&w,FUTEX_WAIT|P,5,&soon,0,0);S(&w,FUTEX_WAIT|P,(1L<<32)+4,0,0,0);
  puts("nothing there");BOTH(bad);puts("no right to it");BOTH(none);puts("odd");BOTH(odd);puts("null");BOTH((void*)0);puts("the kernel's");BOTH(high);
  pthread_t t;pthread_create(&t,0,sleeper,0);long r;while(!(r=f(&w,FUTEX_WAKE|P,1,0,0,0)))usleep(1000);void*was;pthread_join(t,&was);printf("woke: %ld, woken: %ld\n",r,(long)was);
  // A thread at the same place of another page: this one is not to be woken for it.
  word*o=aligned_alloc(4096,8192);o[0]=o[1024]=0;int p=fork();if(!p){alarm(1);f(o,FUTEX_WAIT|P,0,0,0,0);_exit(0);}usleep(100000);S(o+1024,FUTEX_WAKE|P,1,0,0,0);S(o,FUTEX_WAKE|P,1,0,0,0);int st;wait(&st);printf("the child: %d\n",st);
  // Shared memory through another mapping.
  int fd=memfd_create("m",0);ftruncate(fd,4096);word*a=mmap(0,4096,3,MAP_SHARED,fd,0),*b=mmap(0,4096,3,MAP_SHARED,fd,0);p=fork();if(!p)_exit(f(a+3,FUTEX_WAIT,0,0,0,0)?1:7);
  while(!(r=f(b+3,FUTEX_WAKE,1,0,0,0)))usleep(1000);wait(&st);printf("woke through another mapping: %ld, the child: %x\n",r,st);return 0;}
static word stop;static volatile long late[4],asked[4];static word inst;
static void*hammer(void*x){long i=(long)x;word v=1;while(!stop){int before=inst;long a=f(&v,FUTEX_WAKE|P,1,0,0,0),b=f(&v,FUTEX_WAIT|P,0,0,0,0);if(before){asked[i]++;late[i]+=a!=-77;late[i]+=b!=-77;}}return 0;}
static int filter(void){int bad=0;for(int k=0;k<40;k++){int p=fork();if(!p){pthread_t t[4];for(long i=0;i<4;i++)pthread_create(t+i,0,hammer,(void*)i);usleep(3000);
    struct sock_filter q[]={BPF_STMT(BPF_LD|BPF_W|BPF_ABS,0),BPF_JUMP(BPF_JMP|BPF_JEQ|BPF_K,202,0,3),BPF_STMT(BPF_LD|BPF_W|BPF_ABS,24),BPF_JUMP(BPF_JMP|BPF_JEQ|BPF_K,FUTEX_WAKE|P,1,0),BPF_JUMP(BPF_JMP|BPF_JEQ|BPF_K,FUTEX_WAIT|P,0,1),BPF_STMT(BPF_RET|BPF_K,SECCOMP_RET_ERRNO|77),BPF_STMT(BPF_RET|BPF_K,SECCOMP_RET_ALLOW)};
    q[1].jf=4;struct sock_fprog g={7,q};prctl(PR_SET_NO_NEW_PRIVS,1,0,0,0);if(syscall(SYS_seccomp,SECCOMP_SET_MODE_FILTER,SECCOMP_FILTER_FLAG_TSYNC,&g))_exit(9);
    inst=1;usleep(20000);stop=1;long l=0,n=0;usleep(3000);for(int i=0;i<4;i++){l+=late[i];n+=asked[i];}_exit(l?1:n?0:2);}
    int st;waitpid(p,&st,0);bad+=st!=0;if(st)printf("status %x\n",st);}
  printf("%s futex filter: %d of 40 programs got an answer that the filter did not give\n",bad?"WRONG":"ok",bad);return bad!=0;}
int main(int c,char**v){setvbuf(stdout,0,_IOLBF,0);if(c>1&&!strcmp(v[1],"same"))return same();if(c>1&&!strcmp(v[1],"filter"))return filter();int r=race(c>2?atoi(v[2]):10);fflush(stdout);_exit(r);}
