// Hostile guests: evil MODE [ADDRESS]. Every mode prints one line starting with ok or WRONG unless it is meant to die.
#define _GNU_SOURCE
#include <fcntl.h>
#include <pthread.h>
#include <setjmp.h>
#include <grp.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <sys/syscall.h>
#include <time.h>
#include <ucontext.h>
#include <unistd.h>
#define P 4096
#define MAGIC 0xdeadbeefcafef00dUL
static double now(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec+t.tv_nsec/1e9;}
static volatile int halt;static volatile long hits,faults;static char*R;static __thread sigjmp_buf J;
static void segv(int s){__atomic_add_fetch(&faults,1,__ATOMIC_RELAXED);siglongjmp(J,1);}
// Writes into N pages for ever, whether or not they are there.
#define N 32
static void*hammer(void*x){sigsetjmp(J,1);while(!halt)for(int i=0;i<N;i++){*(volatile unsigned long*)(R+i*P+8*(1+(long)x))=MAGIC;hits++;}return 0;}
// The victim, another process: its fresh pages must be zero and stay as it leaves them.
static void victim(double end,int fd){long bad=0,n=0;while(now()<end){unsigned long*m=mmap(0,N*P,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);
  for(int i=0;i<N;i++)m[i*512]=n+1;for(int k=0;k<3;k++)for(int i=0;i<N*512;i++)if(m[i]!=(i%512?0:n+1))bad++;munmap(m,N*P);n++;}
 long r[2]={n,bad};write(fd,r,16);_exit(0);}
static int reuse(int how){
  int p[2];pipe(p);double e=now()+3;fflush(stdout);if(!fork())victim(e,p[1]);
  struct sigaction a={.sa_handler=segv,.sa_flags=SA_NODEFER};sigaction(SIGSEGV,&a,0);sigaction(SIGBUS,&a,0);
  R=mmap(0,N*P,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);pthread_t t;for(long i=0;i<3;i++)pthread_create(&t,0,hammer,(void*)i);
  long rounds=0,bad=0;
  while(now()<e){
    if(how==0){munmap(R,N*P);usleep(20);mmap(R,N*P,3,MAP_PRIVATE|MAP_ANONYMOUS|MAP_FIXED,-1,0);}
    if(how==1)madvise(R,N*P,MADV_DONTNEED);
    if(how==2){mprotect(R,N*P,1);unsigned long s[N*4];for(int i=0;i<N;i++)for(int j=0;j<4;j++)s[i*4+j]=((volatile unsigned long*)R)[i*512+j];
      usleep(10);for(int i=0;i<N;i++)for(int j=0;j<4;j++)if(s[i*4+j]!=((volatile unsigned long*)R)[i*512+j])bad++;
      mprotect(R,N*P,3);madvise(R,N*P,MADV_DONTNEED);}
    rounds++;usleep(5);}
  halt=1;long r[2];read(p[0],r,16);
  int ok=!bad&&!r[1]&&r[0]>10&&rounds>10&&hits>1000;
  printf("%s reuse %d: %ld rounds, %ld writes, %ld faults, changed after protection %ld; victim %ld rounds, foreign words %ld\n",ok?"ok":"WRONG",how,rounds,hits,faults,bad,r[0],r[1]);return !ok;}
// Fork while threads write: the child's memory is one moment. Each thread writes a, then b.
static volatile long W[64][2]__attribute__((aligned(4096)));static struct{volatile long a;char x[P-8];volatile long b;char y[P-8];}Q[3]__attribute__((aligned(4096)));
static void*pairw(void*x){long i=(long)x;while(!halt){Q[i].a++;asm volatile("":::"memory");Q[i].b++;}return 0;}
static int forks(void){pthread_t t;for(long i=0;i<3;i++)pthread_create(&t,0,pairw,(void*)i);long bad=0,n=0;double e=now()+3;
  while(now()<e){int p=fork();if(!p){int b=0;long s[6];for(int i=0;i<3;i++){s[2*i+1]=Q[i].b;s[2*i]=Q[i].a;if(s[2*i]!=s[2*i+1]&&s[2*i]!=s[2*i+1]+1)b=1;}
      for(int k=0;k<200;k++)for(int i=0;i<3;i++)if(Q[i].a!=s[2*i]||Q[i].b!=s[2*i+1])b|=2;
      for(int i=0;i<3;i++){Q[i].a=-5;Q[i].b=-5;}_exit(b);}
    int st;waitpid(p,&st,0);if(st)bad++;n++;for(int i=0;i<3;i++)if(Q[i].a<0)bad++;}
  halt=1;printf("%s fork: %ld forks while three threads write, %ld bad\n",bad||n<10?"WRONG":"ok",n,bad);return bad||n<10;}
// A child's threads read a page it shares with its parent. The child writes, so it gets a copy; its other threads must not see what
// the parent then writes to its own.
static volatile long*sh,*cx;static void*rd(void*a){long b=0;__atomic_add_fetch(&sh[1],1,__ATOMIC_SEQ_CST);while(!sh[3])if(cx[0]==MAGIC)b=1;if(b)__atomic_add_fetch(&sh[2],1,__ATOMIC_SEQ_CST);return 0;}
static int cow(void){
  // Another page each round, or our kernel copies it ahead of the write.
  enum{ALL=4096};sh=mmap(0,P,3,MAP_SHARED|MAP_ANONYMOUS,-1,0);volatile long*all=mmap(0,ALL*P,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);
  long n=0;double e=now()+3;unsigned r=1;
  while(now()<e){volatile long*x=cx=all+(n*1237%ALL)*512;x[0]=1;x[8]=1;sh[0]=0;sh[1]=0;sh[3]=0;
    int p=fork();if(!p){pthread_t t[2];
      for(int i=0;i<2;i++)pthread_create(&t[i],0,rd,0);while(sh[1]<2);
      sh[0]=1;x[8]=2;for(volatile int i=0;i<200000;i++);sh[3]=1;for(int i=0;i<2;i++)pthread_join(t[i],0);_exit(0);}
    double z=now()+1;while(!sh[0]&&now()<z);r=r*1103515245+12345;for(volatile int i=(r>>8)%30000;i>0;i--);x[0]=MAGIC;
    waitpid(p,0,0);n++;}
  printf("%s cow: %ld children, %ld saw the parent's later write\n",sh[2]||n<10?"WRONG":"ok",n,sh[2]);return sh[2]!=0;}
// Threads live on small mappings while others fork and take the pool apart. Every block must be zero, then keep its owner's words.
static volatile long pbad,pn,fk;
static void*blocks(void*x){long me=(long)x;unsigned r=me*77+1;struct{unsigned long*p;int n;}q[8]={0};
  for(long k=1;!halt;k++){r=r*1103515245+12345;int i=(r>>16)%8;
    if(q[i].p){for(int j=0;j<q[i].n;j++)if(q[i].p[j*512]!=(unsigned long)q[i].p+me)pbad++;if(munmap(q[i].p,q[i].n*P))pbad++;q[i].p=0;}
    int n=1+(r>>20)%6;unsigned long*m=mmap(0,n*P,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);if(m==MAP_FAILED){pbad++;continue;}
    for(int j=0;j<n;j++){if(m[j*512]|m[j*512+511])pbad++;m[j*512]=(unsigned long)m+me;}
    q[i].p=m;q[i].n=n;__atomic_add_fetch(&pn,1,__ATOMIC_RELAXED);
    if(me==1&&k%64==0)mprotect(m,P,1),mprotect(m,P,3);      // our kernel must dissolve the pool
  }return 0;}
static int pool(int f){pthread_t t[3];double e=now()+3;for(long i=0;i<3;i++)pthread_create(&t[i],0,blocks,(void*)(i+(f?2:1)));
  while(now()<e){if(!f){usleep(1000);continue;}int p=fork();if(!p){long b=pbad;halt=0;alarm(5);pn=0;
      for(int k=0;k<40;k++){unsigned long*m=mmap(0,2*P,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);if(m[0]|m[1023])_exit(1);m[0]=m[1023]=7;if(k&1)munmap(m,2*P);}_exit(0);}
    int st=0;waitpid(p,&st,0);if(st)pbad++;fk++;}
  halt=1;for(int i=0;i<3;i++)pthread_join(t[i],0);
  printf("%s pool: %ld blocks by three threads, %ld forks, %ld bad\n",pbad||pn<1000?"WRONG":"ok",pn,fk,pbad);return pbad!=0;}
// The moment a full pool is replaced. One thread keeps blocks, so that pools fill and are given up; two take and return blocks all the
// time, some of them from a pool given up meanwhile; the main thread forks. New processes all the time: our kernel waits longer for each
// further pool. Every page holds the number of its block, so pages given out twice show, and a new block must be zero.
static volatile long seq;struct blk{unsigned long*p,id;int n;};static struct blk keep[1500];static volatile int kept;
static int fillb(struct blk*q,int n){unsigned long*m=mmap(0,n*P,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);if(m==MAP_FAILED)return 1;int bad=0;
  unsigned long id=(__atomic_add_fetch(&seq,1,__ATOMIC_RELAXED)<<8)|1;for(int j=0;j<n;j++){if(m[j*512]|m[j*512+511])bad=1;m[j*512]=m[j*512+511]=id+j;}
  q->p=m;q->n=n;q->id=id;return bad;}
static int right(struct blk*q){for(int j=0;j<q->n;j++)if(q->p[j*512]!=q->id+j||q->p[j*512+511]!=q->id+j)return 0;return 1;}
static void*churn(void*x){unsigned r=(long)x*7919+1;struct blk q[24]={0};
  for(;!halt;){r=r*1103515245+12345;struct blk*b=&q[(r>>16)%24];if(b->p){if(!right(b))pbad++;if(munmap(b->p,b->n*P))pbad++;b->p=0;}
    if(fillb(b,1+(r>>20)%5))pbad++;pn++;}
  for(int i=0;i<24;i++)if(q[i].p&&!right(&q[i]))pbad++;return 0;}
static void*keeper(void*x){for(int i=0;i<1500&&!halt;i++){if(fillb(&keep[i],1+i%4))pbad++;__atomic_store_n(&kept,i+1,__ATOMIC_RELEASE);
  if(i%16==15)usleep(200);}while(!halt)usleep(200);return 0;}
static int replace_one(unsigned r){pthread_t t[3];pthread_create(&t[0],0,keeper,0);pthread_create(&t[1],0,churn,(void*)(r+1L));pthread_create(&t[2],0,churn,(void*)(r+2L));
  double e=now()+.04;while(now()<e){r=r*1103515245+12345;usleep((r>>16)%3000);int k=__atomic_load_n(&kept,__ATOMIC_ACQUIRE);int p=fork();
    if(!p){alarm(5);for(int i=0;i<k;i++)if(!right(&keep[i]))_exit(1);     // it has its own books: fill them, and give up that pool too
      struct blk b[300];for(int i=0;i<300;i++)if(fillb(&b[i],1+i%3))_exit(2);for(int i=0;i<300;i++)if(!right(&b[i])||munmap(b[i].p,b[i].n*P))_exit(3);
      for(int i=0;i<k;i++)if(!right(&keep[i]))_exit(4);_exit(0);}
    int st=0;waitpid(p,&st,0);if(st)pbad++;fk++;}
  halt=1;for(int i=0;i<3;i++)pthread_join(t[i],0);for(int i=0;i<kept;i++)if(!right(&keep[i])||munmap(keep[i].p,keep[i].n*P))pbad++;
  return pbad!=0;}
static int replace(void){long*sum=mmap(0,P,3,MAP_SHARED|MAP_ANONYMOUS,-1,0);double e=now()+3;unsigned r=1;
  while(now()<e){int p=fork();if(!p){alarm(20);int b=replace_one(r);sum[2]+=pn+kept;sum[3]+=fk;_exit(b);}int st=0;waitpid(p,&st,0);sum[0]++;if(st)sum[1]++;r=r*1103515245+12345;}
  printf("%s replace: %ld processes, %ld blocks, %ld forks, %ld bad\n",sum[1]?"WRONG":sum[0]<5?"not enough samples,":"ok",sum[0],sum[2],sum[3],sum[1]);return sum[1]!=0;}
// The host replaces the pages of /tmp/hostfile at every line we print (pk hostdrop). Page j holds 0xabcd000000000000|round<<16|j in every
// word. A process beside us takes and fills new pages all the time: its data must never show in our mapping of the file.
static int hostfile(void){int f;while((f=open("/tmp/hostfile",O_RDONLY))<0)usleep(1000);unsigned long*m=mmap(0,64*P,1,MAP_PRIVATE,f,0),bad=0,n=0,r=0,old=0;double e=now()+3;
  int k=fork();if(!k)while(1){unsigned long*q=mmap(0,64*P,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);for(int i=0;i<64*512;i++)q[i]=0x5555;munmap(q,64*P);}
  int t=fork();if(!t)while(1){write(1,".\n",2);usleep(500);}
  while(now()<e){for(int i=0;i<200;i++)for(int j=0;j<64;j++){unsigned long v=*(volatile unsigned long*)&m[j*512+(n&511)];n++;if((v>>48)!=0xabcd||(v&65535)!=j)bad++;if(v!=old&&j==0){old=v;r++;}}}
  kill(k,9);kill(t,9);printf("\n%s hostfile: %lu words read, %lu rounds seen, %lu foreign\n",bad||r<20?"WRONG":"ok",n,r,bad);return bad||r<20;}
// Overwrite the control pages of all lanes, own ones included.
#define MARK 0xfeedfacecafebeefUL
static void*scribble(void*x){unsigned r=(long)x*7919+1;for(;;){r=r*1103515245+12345;*(volatile unsigned long*)(0x710000000000UL+(r>>4)%(4*0x8000)/8*8)=r&3?r*0x9e3779b97f4a7c15UL:r&4?0:MARK;}}
// Marks of another guest in the control pages of this process.
static long marks(void){long n=0;for(volatile unsigned long*p=(void*)0x710000000000UL,*e=p+4*0x8000/8;p<e;p++)n+=*p==MARK;return n;}
static void*burst(void*x){for(;;){double e=now()+.002;while(now()<e);usleep(300);}}
static void*calls(void*x){for(;;)syscall(SYS_getppid);}
// Return through the worker's own rt_sigreturn with every signal blocked, then never stop.
// The same with a small file that we read with calls: whoever begins to read after the change must see it.
// The host gets 20 ms for its write: with 2 ms a busy host was sometimes later, and that looked like old contents.
// Whether contents were old can't be told here: a busy host may write late. So each read is noted, with the cycle counter from before
// it, and `pk hostdrop`, which knows when each write was finished, judges. Printed at the end, since every line makes the host write.
static int hostread(void){int f,bad=0,n=0;static unsigned long a[8],r[2000][2];while((f=open("/tmp/hostfile",O_RDONLY))<0)usleep(1000);close(f);double e=now()+2;
  while(now()<e&&n<1998){
    f=open("/tmp/hostfile",O_RDONLY);write(1,".\n",2);
    // Now and then without a call: who sleeps leaves its lane, and what our kernel remembered for it may go for that alone.
    if(n%4)usleep(5000);else for(unsigned long t=__builtin_ia32_rdtsc();__builtin_ia32_rdtsc()-t<10000000;);
    for(int k=0;k<2;k++){r[n][1]=__builtin_ia32_rdtsc();if(read(f,a,64)!=64)bad++;close(f);r[n++][0]=a[0]>>16&0xffffffff;if(!k)f=open("/tmp/hostfile",O_RDONLY);}}
  puts("");for(int i=0;i<n;i++)printf("read %lu %lu\n",r[i][0],r[i][1]);
  printf("reads: %d, short %d\n",n,bad);return bad||n<40;}
static void*blocked(void*x){static ucontext_t u;static char st[65536];unsigned long at=(unsigned long)x;
  ucontext_t*c=&u;getcontext(c);memset(&c->uc_sigmask,0xff,8);c->uc_mcontext.fpregs=0;
  extern char spin[];asm("jmp 9f\n.globl spin\nspin: jmp spin\n9:");
  c->uc_mcontext.gregs[REG_RIP]=(long)spin;c->uc_mcontext.gregs[REG_RSP]=(long)(st+60000);c->uc_mcontext.gregs[REG_CSGSFS]=0x2b000000000033L;c->uc_mcontext.gregs[REG_EFL]=0x202;
  asm volatile("mov %0,%%rsp\n mov $15,%%eax\n jmp *%1"::"r"(c),"r"(at):"rax");return 0;}
int main(int n,char**a){setvbuf(stdout,0,_IOLBF,0);pthread_t t;char*m=a[1];
 if(!strcmp(m,"unmap"))return reuse(0);if(!strcmp(m,"dontneed"))return reuse(1);if(!strcmp(m,"protect"))return reuse(2);if(!strcmp(m,"fork"))return forks();if(!strcmp(m,"cow"))return cow();if(!strcmp(m,"hostfile"))return hostfile();if(!strcmp(m,"hostread"))return hostread();if(!strcmp(m,"replace"))return replace();if(!strcmp(m,"pool"))return pool(0);if(!strcmp(m,"poolfork"))return pool(1);
 if(!strcmp(m,"tell")){char*b=mmap(0,64*4096,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);memset(b,'A',64*4096);write(1,"ready\n",6);while(access("/tmp/go",0))usleep(n>3?atoi(a[3]):1000); // Long enough: the machine comes to rest, and its process is prepared before the timer.
  for(int i=0;i<64;i++){char*p=b+i*4096;if(a[2][0]=='w')write(1,p,4096);else{int z=0;for(int j=0;j<4096;j++)z+=p[j]!='A';if(z)write(1,"\0",1);else write(1,"A",1);}}return 0;}
 if(!strcmp(m,"tick")){if(fork())return 0;setsid();for(int i=0;i<atoi(a[2]);i++)usleep(1000000);int f=creat("/tmp/end",0644);write(f,"end\n",4);_exit(0);}
 if(!strcmp(m,"scribble")){for(long i=0;i<4;i++){pthread_create(&t,0,scribble,(void*)i);pthread_create(&t,0,calls,0);}sleep(2);puts("scribble survived");return 0;}
 if(!strcmp(m,"block")){for(int i=0;i<3;i++){pthread_create(&t,0,blocked,(void*)strtoul(a[2],0,16));usleep(1000);}sleep(2);puts("block: main thread still served");return 0;}
 // For pk heir. mess: several users one after the other wreck their processes and end. sane: ordinary children; none may fail.
 if(!strcmp(m,"mess")){for(int k=0;k<12;k++){int p=fork();if(!p){setuid(1000+k%3);alarm(1);for(long i=0;i<4;i++){pthread_create(&t,0,scribble,(void*)i);pthread_create(&t,0,calls,0);}usleep(150000);_exit(0);}waitpid(p,0,0);}puts("ok mess");return 0;}
 if(!strcmp(m,"sane")){long*seen=mmap(0,4096,3,MAP_SHARED|MAP_ANONYMOUS,-1,0);int bad=0,st;for(int k=0;k<60;k++){int p=fork();if(!p){alarm(5);if(n>2)__sync_fetch_and_add(seen,marks());pthread_t q;long*b=malloc(1<<20);for(int i=0;i<131072;i++)b[i]=i*k;pthread_create(&q,0,(void*(*)(void*))getppid,0);pthread_join(q,0);for(int i=0;i<131072;i++)if(b[i]!=(long)i*k)_exit(2);_exit(0);}waitpid(p,&st,0);if(st){bad++;if(bad<4)printf("  child %d ended with %x\n",k,st);}}bad+=*seen>0;
  printf("%s sane: 60 ordinary children, %d broken, %ld words of another guest\n",bad?"WRONG":"ok",bad,*seen);return bad!=0;}
 // For pk relapse: threads that start only after the time at which the process is wrecked, so that all lanes have to go on after going back.
 // For pk relapse: counts, and wrecks its process, without a call, as soon as /tmp/turn exists. The host then goes back to before that.
 if(!strcmp(m,"turn")){long n=0;double e=now()+3;pthread_t q[3];int on=0;while(now()<e){if(!on&&now()>e-2){on=1;for(int i=0;i<3;i++)pthread_create(&q[i],0,burst,0);}char*b=malloc(65536);memset(b,1,65536);free(b);n++;usleep(1000);
   
   // The stacks of all lanes. Only those that stand still are in use, so we live on until another lane has to go on for us.
   if(!access("/tmp/turn",F_OK)){for(;;)for(int l=0;l<4;l++)for(int i=4096;i<0x8000;i+=8)*(volatile unsigned long*)(0x710000000000UL+l*0x8000+i)=MARK;}}printf("%s turn: %ld rounds\n",n>200?"ok":"WRONG",n);return 0;}
 // For pk back: holds a[2] MB, reads all of it once and then every 16th page before each line it prints.
 if(!strcmp(m,"beat")){long n=atol(a[2])<<20,x=0;char*b=mmap(0,n,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);for(long i=0;i<n;i+=4096)b[i]=i>>12;for(long k=0;;k++){for(long i=(k%16)*4096;i<n;i+=65536)x+=b[i];b[k*4096%n]=k;printf("%ld\n",x);usleep(500);}}
 // For pk greedy: 200 processes at once, each of them at work again and again. How many end well is said, not judged.
 if(!strcmp(m,"greedy")){int st,ok=0,no=0;for(int k=0;k<200;k++){int p=fork();if(p<0)no++;if(!p){char*b=malloc(65536);for(int i=0;i<60;i++){memset(b,k,65536);usleep(20000);if(b[777]!=(char)k)_exit(1);}_exit(0);}}
  while(wait(&st)>0)ok+=!st;printf("greedy: 200 processes, %d ended well, %d refused\n",ok,no);return 0;}
 // More processes than our kernel has places for, no two with the same rights: every one needs a new confined process.
 if(!strcmp(m,"users")){int bad=0,st;for(int k=0;k<3000;k+=4){int p[4];for(int i=0;i<4;i++)if(!(p[i]=fork())){char*b=malloc(65536);memset(b,1,65536);_exit(setgroups(1,(gid_t[]){k+i})||setuid(5000+k+i)||getuid()!=5000+k+i);}for(int i=0;i<4;i++){waitpid(p[i],&st,0);bad+=st!=0;}}
  printf("%s users: 3000 processes, %d broken\n",bad?"WRONG":"ok",bad);return bad!=0;}
 return 9;}
