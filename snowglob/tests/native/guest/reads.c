// reads SECS [SEED] | reads steps=NUMBER [SEED], so long that a busy host changes nothing about how much it does | reads blocks SECS: what do system calls read from our memory, and what do they put there? 24 areas in all states a page can have; random steps:
// write a word, move, unmap, remap, protect, give back, fork (parent and child both go on), let another thread or process write. We remember what
// must be there. Each check goes through a random call, so that our kernel, not only the program, has to see the newest contents.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/uio.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#include <linux/futex.h>
typedef unsigned long u;
#define P 4096ul
#define K 24
enum{ANON,FILEP,SHARED,FILES};
static struct area{char*p;int pages,kind,f,ro;u want[4];int at[4];}a[K];   // four words in each area, at these offsets
static struct {u calls[20],steps,forks,bad;}*sum;
static u s;static int pip[2],sk[2],dg[2],mf,dir,depth;static char last[32];static double end;
static u rnd(void){s^=s<<13;s^=s>>7;s^=s<<17;return s;}
static double now(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec+t.tv_nsec/1e9;}
static u most;static int over(void){return most?sum->steps>=most:now()>=end;}
static const char*names[]={"write","writev","pwrite","send","sendmsg","sendto","vmsplice","futex","path","setsockopt","ioctl","argv","process_vm","read","readv","recv","pread","stat"};
static void wrong(int c,struct area*x,int i,u got){if(__sync_fetch_and_add(&sum->bad,1)<6)printf("  %s: %lx, not %lx; kind %d, %d pages, word %d, depth %d, after %s\n",names[c],got,x->want[i],x->kind,x->pages,i,depth,last);}
static void fresh(struct area*x){static const int n[]={1,1,1,2,3,16,17,130};x->pages=n[rnd()%8];x->kind=rnd()%8<5?ANON:1+rnd()%3;x->ro=0;x->f=-1;
  int fl=x->kind==ANON||x->kind==FILEP?MAP_PRIVATE:MAP_SHARED;if(x->kind==ANON||x->kind==SHARED)fl|=MAP_ANONYMOUS;else{x->f=memfd_create("a",0);ftruncate(x->f,x->pages*P);}
  x->p=mmap(0,x->pages*P,3,fl,x->f,0);if(x->p==MAP_FAILED){perror("mmap");_exit(9);}
  for(int i=0;i<4;i++){int again;do{x->at[i]=(rnd()%x->pages)*P+rnd()%510*8;again=0;for(int j=0;j<i;j++)again|=x->at[j]==x->at[i];}while(again);x->want[i]=0;}}
static void gone(struct area*x){munmap(x->p,x->pages*P);if(x->f>=0)close(x->f);}
// Through a call: is the word what we last put there?
static void look(struct area*x,int i){char*q=x->p+x->at[i];u w=x->want[i],g=~w;int c=rnd()%13;long r=0;struct iovec v={q,8};struct msghdr m={.msg_iov=&v,.msg_iovlen=1};
  if(c==11&&rnd()%16)c=0;                       // exec is slow
  switch(c){
  case 0:r=write(pip[1],q,8);read(pip[0],&g,8);break;
  case 1:r=writev(pip[1],&v,1);read(pip[0],&g,8);break;
  case 2:r=pwrite(mf,q,8,depth*8);pread(mf,&g,8,depth*8);break;
  case 3:r=send(sk[0],q,8,0);read(sk[1],&g,8);break;
  case 4:r=sendmsg(sk[0],&m,0);read(sk[1],&g,8);break;
  case 5:r=sendto(dg[0],q,8,0,0,0);read(dg[1],&g,8);break;
  case 6:r=vmsplice(pip[1],&v,1,0);if(r<0){r=8;g=w;c=-1;}else read(pip[0],&g,8);break;
  case 7:{struct timespec t={0,1000};int lo=(int)w;r=syscall(SYS_futex,q,FUTEX_WAIT_PRIVATE,lo,&t,0,0);int e=errno;r=8;if(e==ETIMEDOUT)g=w;else if(e==EINTR)g=w;            // the word was what we said
      if(g==w){t.tv_nsec=1000;if(syscall(SYS_futex,q,FUTEX_WAIT_PRIVATE,lo+1,&t,0,0)!=-1||errno!=EAGAIN)g=~w;}break;}
  case 8:{// the word as a name that does not exist, or does
      char nm[9]={0};memcpy(nm,&w,8);if(strlen(nm)<8||strchr(nm,'/')||x->at[i]%P>4080){r=8;g=w;c=-1;break;}
      char*z=q+8;if(x->ro||*z){r=8;g=w;c=-1;break;}int d=openat(dir,nm,O_CREAT|O_EXCL,0600);close(d);r=faccessat(dir,q,F_OK,0)?-1:8;g=r==8?w:~w;r=8;unlinkat(dir,nm,0);break;}
  case 9:{int lo=(int)w,b=0;socklen_t l=4;if(lo<=0||setsockopt(sk[1],SOL_SOCKET,SO_RCVLOWAT,q,4)||getsockopt(sk[1],SOL_SOCKET,SO_RCVLOWAT,&b,&l)){r=8;g=w;c=-1;}else{g=b==lo?w:~w;r=8;}int one=1;setsockopt(sk[1],SOL_SOCKET,SO_RCVLOWAT,&one,4);break;}
  case 10:{int one=(int)w;int y[2];pipe(y);r=ioctl(y[0],FIONBIO,q);int nb=!!(fcntl(y[0],F_GETFL)&O_NONBLOCK);g=nb==!!one?w:~w;r=8;close(y[0]);close(y[1]);break;}
  case 11:{char nm[9]={0};memcpy(nm,&w,8);if(strlen(nm)<8||x->ro||x->at[i]%P>4080||q[8]){r=8;g=w;c=-1;break;}int y[2];pipe(y);char*av[]={"reads","echo",q,0};int k=vfork();
      if(!k){dup2(y[1],1);execv("/proc/self/exe",av);_exit(7);}close(y[1]);r=read(y[0],&g,8);close(y[0]);waitpid(k,0,0);break;}
  case 12:{struct iovec l={&g,8};r=process_vm_readv(getpid(),&l,1,&v,1,0);if(r<0){r=8;g=w;c=-1;}break;}
  }
  if(c<0)return;__sync_fetch_and_add(&sum->calls[c],1);if(r!=8||g!=w)wrong(c,x,i,r==8?g:(u)-errno);
  u own;memcpy(&own,q,8);if(own!=w)wrong(c,x,i,own);}
static u word(void){u w=0;for(int i=0;i<8;i++)w=w<<8|('a'+rnd()%26);return rnd()%3?w:rnd();}
// Let a call put a word there.
static void fill(struct area*x,int i){char*q=x->p+x->at[i];u w=word();struct iovec v={q,8};int c=13+rnd()%4;long r=0;struct msghdr m={.msg_iov=&v,.msg_iovlen=1};
  switch(c){case 13:write(pip[1],&w,8);r=read(pip[0],q,8);break;case 14:write(pip[1],&w,8);r=readv(pip[0],&v,1);break;
  case 15:write(sk[1],&w,8);r=rnd()%2?recv(sk[0],q,8,0):recvmsg(sk[0],&m,0);break;case 16:pwrite(mf,&w,8,depth*8);r=pread(mf,q,8,depth*8);break;}
  x->want[i]=w;__sync_fetch_and_add(&sum->calls[c],1);u g;memcpy(&g,q,8);if(r!=8||g!=w)wrong(c,x,i,r==8?g:(u)-errno);}
static struct{char*q;u w;}job;static void*other(void*z){*(volatile u*)job.q=job.w;return 0;}
static void setup(void){pipe(pip);socketpair(AF_UNIX,SOCK_STREAM,0,sk);socketpair(AF_UNIX,SOCK_DGRAM,0,dg);mf=memfd_create("m",0);
  char n[32];sprintf(n,"/tmp/rd%d",getpid());mkdir(n,0700);dir=open(n,O_DIRECTORY);}   // of our own: parent and child use the same words
#define DO(w) strcpy(last,w)
static void step(void){struct area*x=&a[rnd()%K];int i=rnd()%4;char*q=x->p+x->at[i];__sync_fetch_and_add(&sum->steps,1);
  int o=rnd()%100;if(x->ro&&o>=30&&o<80)o=95;
  if(o<30)look(x,i);
  else if(o<52){u w=word();DO("a write");*(volatile u*)q=w;x->want[i]=w;if(rnd()%2)look(x,i);}
  else if(o<64){DO("a call that fills");fill(x,i);}
  else if(o<67){DO("another thread's write");job.q=q;job.w=x->want[i]=word();pthread_t t;pthread_create(&t,0,other,0);pthread_join(t,0);look(x,i);}
  else if(o<70){if(x->kind<SHARED)return;DO("another process's write");u w=x->want[i]=word();int p=fork();if(!p){*(volatile u*)q=w;_exit(0);}waitpid(p,0,0);look(x,i);}
  else if(o<73){if(x->kind!=FILES)return;DO("a write to the file");u w=x->want[i]=word();pwrite(x->f,&w,8,x->at[i]);look(x,i);}
  else if(o<77){DO("a move");char*n=mmap(0,x->pages*P,0,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);char*r=mremap(x->p,x->pages*P,x->pages*P,MREMAP_MAYMOVE|MREMAP_FIXED,n);if(r!=n){perror("mremap");_exit(9);}
    char*old=mmap(x->p,P,3,MAP_PRIVATE|MAP_ANONYMOUS|MAP_FIXED_NOREPLACE,-1,0);x->p=r;look(x,i);if(old!=MAP_FAILED){u g=1;write(pip[1],old,8);read(pip[0],&g,8);if(g)wrong(0,x,i,g);munmap(old,P);}}
  else if(o<80){if(x->kind!=ANON)return;DO("giving back");madvise(x->p,x->pages*P,MADV_DONTNEED);memset(x->want,0,32);look(x,i);}
  else if(o<86){DO("unmap and map");gone(x);fresh(x);look(x,i);}
  else if(o<90){DO("small blocks");char*b[40];for(int k=0;k<40;k++){b[k]=mmap(0,P,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);*(u*)b[k]=0xbadbadbad;}for(int k=0;k<40;k++)munmap(b[k],P);look(x,i);}
  else if(o<97){DO("a change of rights");x->ro=!x->ro;mprotect(x->p,x->pages*P,x->ro?1:3);look(x,i);}
  else if(o<99&&depth<3){DO("a fork");__sync_fetch_and_add(&sum->forks,1);u seed=rnd();int p=fork();
    if(!p){depth++;setup();s=seed|1;for(int k=0;k<K;k++)if(a[k].kind>=SHARED){gone(&a[k]);fresh(&a[k]);}   // the parent goes on writing there
      int n=20+rnd()%150;while(n--&&!over())step();for(int k=0;k<K;k++)for(int j=0;j<4;j++)look(&a[k],j);char d[32];sprintf(d,"/tmp/rd%d",getpid());rmdir(d);_exit(0);}
    int n=rnd()%60;while(n--&&!over())step();int st;   // without the clock 2 s sometimes became 8, also on Linux
waitpid(p,&st,0);if(st){printf("  a child ended with %x\n",st);__sync_fetch_and_add(&sum->bad,1);}DO("a child's end");}
}
// The random steps meet this order only by luck, so here it is made: small blocks, a fork that shares them, a call that reads them, another
// small block (then all of them get new pages at once), a write by the program, and a call that reads again.
static int blocks(double secs){enum{N=64};char*b[N];u n=0,bad=0;pipe(pip);double end=now()+secs;
  for(int k=0;k<N;k++){b[k]=mmap(0,P,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);*(u*)b[k]=k;}
  while(now()<end){int p=fork();if(!p){int wrong=0;u g;for(int k=0;k<N;k++){write(pip[1],b[k],8);read(pip[0],&g,8);wrong+=g!=k;}
      for(int k=0;k<4;k++)*(u*)mmap(0,P,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0)=1;
      for(int k=0;k<N;k++){*(volatile u*)b[k]=k+1000;write(pip[1],b[k],8);read(pip[0],&g,8);wrong+=g!=k+1000;}_exit(wrong);}
    int st;waitpid(p,&st,0);n++;if(st){if(bad++<3)printf("  a child: %d words read by calls are not what it wrote (%x)\n",WEXITSTATUS(st),st);}}
  printf("%s blocks: %lu forks, %lu with wrong data\n",bad?"WRONG":n<20?"not enough samples,":"ok",n,bad);return bad!=0||n<20;}
int main(int c,char**v){if(c>2&&!strcmp(v[1],"echo")){write(1,v[2],8);return 0;}
  if(c>2&&!strcmp(v[1],"blocks"))return blocks(atof(v[2]));
  setvbuf(stdout,0,_IOLBF,0);s=c>2?atol(v[2]):(u)time(0)*2654435761u|1;u seed=s;sum=mmap(0,P,3,MAP_SHARED|MAP_ANONYMOUS,-1,0);
  setup();for(int k=0;k<K;k++)fresh(&a[k]);if(!strncmp(v[1],"steps=",6))most=atol(v[1]+6);end=now()+atof(v[1]);while(!over())step();
  printf("%s reads: seed %lu, %lu steps, %lu forks, %lu wrong;",sum->bad?"WRONG":sum->steps<2000?"not enough samples:":"ok",seed,sum->steps,sum->forks,sum->bad);for(int k=0;k<17;k++)printf(" %s %lu",names[k],sum->calls[k]);puts("");return sum->bad!=0;}
