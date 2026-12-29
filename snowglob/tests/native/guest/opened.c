// Calls on opened files. `opened race`: whoever has seen that a change is finished must not read the old state.
// `opened random SEED STEPS`: random calls on files opened for reading; prints a sum of all results, to compare with the same run natively.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <sched.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/file.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
static double now(){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec+t.tv_nsec/1e9;}
static char P[64];static volatile long done_,want,fdw=-1,step_,stop_;static long bad,n;
#define N 3000
// 0: written over in place. 1: stored through a shared mapping. 2: made longer.
static int how;
static void*writer(void*x){
  int f=open(P,O_RDWR);long v[N/8];char*m=how==1?mmap(0,4096,3,MAP_SHARED,f,0):0;
  for(long i=done_+1;!stop_;i++){
    if(how==2){if(ftruncate(f,N+i%100000))abort();}
    else if(m)__atomic_store_n((long*)m,i,__ATOMIC_SEQ_CST);
    else{for(int k=0;k<N/8;k++)v[k]=i;if(pwrite(f,v,N/8*8,0)!=N/8*8)abort();}
    __atomic_store_n(&done_,i,__ATOMIC_SEQ_CST);
    for(volatile int k=0;k<(i%7)*300;k++);
  }
  close(f);return 0;
}
static void race(int h,double secs){
  how=h;stop_=0;done_=0;pthread_t t;int f=open(P,O_RDWR|O_CREAT|O_TRUNC,0644);char z[N]={0};if(write(f,z,N)!=N)abort();close(f);
  pthread_create(&t,0,writer,0);bad=n=0;
  for(double e=now()+secs;now()<e;n++){
    f=open(P,O_RDONLY);struct stat s;long v[N/8],lo;
    // Let changes happen between open and read.
    for(volatile int k=0;k<(n%5)*200;k++);
    lo=__atomic_load_n(&done_,__ATOMIC_SEQ_CST);
    if(h==2){fstat(f,&s);long hi=__atomic_load_n(&done_,__ATOMIC_SEQ_CST)+1;long g=s.st_size-N;if(hi-lo<50000&&lo%100000+2<=hi%100000&&(g<lo%100000||g>hi%100000))bad++;if(hi==lo+1&&lo%100000<99999&&g<lo%100000)bad++;}
    else{if(read(f,v,sizeof v)!=N/8*8)bad++;if(v[0]<lo)bad++;}
    close(f);
  }
  stop_=1;pthread_join(t,0);
  printf("%s %s: %ld files read while another thread changed them %ld times, %ld old\n",bad||n<1000||done_<1000?"WRONG":"ok",h==0?"write":h==1?"mapping":"size",n,done_,bad);
}
// The other thread asks at once about what this one just did to a descriptor.
static void*asker(void*x){
  long seen=0;while(!stop_){long s=__atomic_load_n(&step_,__ATOMIC_SEQ_CST);if(s==seen){sched_yield();continue;}seen=s;
    int f=fdw;long r=want==-1?(fcntl(f,F_GETFD)==-1&&errno==EBADF?-1:0):lseek(f,0,SEEK_CUR);
    if(r!=want)bad++;n++;__atomic_store_n(&step_,-s,__ATOMIC_SEQ_CST);seen=-s;}
  return 0;
}
static long tell(int f,long w){fdw=f;want=w;long s=labs(step_)+1;__atomic_store_n(&step_,s,__ATOMIC_SEQ_CST);while(__atomic_load_n(&step_,__ATOMIC_SEQ_CST)==s&&!stop_)sched_yield();return 0;}
static void fds(double secs){
  pthread_t t;stop_=0;step_=0;bad=n=0;pthread_create(&t,0,asker,0);char b[N];
  for(double e=now()+secs;now()<e;){
    int f=open(P,O_RDONLY);long k=1+n%900;if(read(f,b,k)!=k)bad++;tell(f,k);
    int g=dup(f);if(read(f,b,k)!=k)bad++;tell(g,2*k);
    // The other descriptor moves the common position; then this one goes on from there.
    lseek(g,5,SEEK_SET);if(lseek(f,0,SEEK_CUR)!=5)bad++;
    close(f);tell(f,-1);int h=open(P,O_RDONLY);if(h!=f)bad++;
    if(!fork()){int w=lseek(h,0,SEEK_CUR);_exit(read(h,b,10)==10&&w==0?0:1);}
    int st;wait(&st);if(st||lseek(h,0,SEEK_CUR)!=10)bad++;
    close(g);close(h);tell(h,-1);
  }
  stop_=1;pthread_join(t,0);
  printf("%s descriptors: %ld questions, %ld wrong answers\n",bad||n<1000?"WRONG":"ok",n,bad);
}
// Closing a file releases a lock somebody waits for.
static void locks(double secs){
  bad=n=0;int st;
  for(double e=now()+secs;now()<e;n++){
    int f=open(P,O_RDONLY),p[2];if(flock(f,LOCK_SH)||pipe(p))abort();
    pid_t c=fork();if(!c){close(f);int g=open(P,O_RDONLY);char x=1;if(write(p[1],&x,1)!=1)_exit(2);alarm(2);_exit(flock(g,LOCK_EX));}
    char x;if(read(p[0],&x,1)!=1)abort();close(p[0]);close(p[1]);usleep(300);close(f);
    // Spin without a call, so that nothing else tells the kernel.
    for(volatile int k=0;k<200000;k++);
    wait(&st);if(st)bad++;
  }
  printf("%s locks: %ld times, %ld waited in vain\n",bad||n<100?"WRONG":"ok",n,bad);
}
// Threads copy descriptors at the same time: no number may be given twice, and each copy must lead to its own file.
static void*copier(void*x){
  char q[64];snprintf(q,64,"%s.%ld",P,(long)x);int o=open(q,O_RDWR|O_CREAT|O_TRUNC,0644);struct stat a,b;fstat(o,&a);close(o);long c=0,w=0;
  while(!stop_){int f=open(q,O_RDONLY),d=fcntl(f,F_DUPFD_CLOEXEC,3);if(d<0||d==f||fcntl(d,F_SETFD,0)||fcntl(d,F_GETFD)||fstat(d,&b)||b.st_ino!=a.st_ino)w++;if(close(f))w++;if(fstat(d,&b)||b.st_ino!=a.st_ino)w++;if(close(d))w++;c++;}
  unlink(q);__atomic_add_fetch(&bad,w,5);__atomic_add_fetch(&n,c,5);return 0;
}
static void copies(double secs){
  pthread_t t[3];stop_=0;bad=n=0;for(long i=0;i<3;i++)pthread_create(t+i,0,copier,(void*)i);usleep(secs*1e6);stop_=1;for(int i=0;i<3;i++)pthread_join(t[i],0);
  printf("%s copies: %ld made by three threads, %ld wrong\n",bad||n<1000?"WRONG":"ok",n,bad);
}
static unsigned long sum=14695981039346656037ul;static unsigned rs;static unsigned rnd(unsigned m){rs^=rs<<13;rs^=rs>>17;rs^=rs<<5;return rs%m;}
static void add(const void*p,long k){for(long i=0;i<k;i++)sum=(sum^((unsigned char*)p)[i])*1099511628211ul;}
static void res(long r){if(r<0)r=-errno;add(&r,8);}
static int tr;
static void randomly(int seed,long steps){
  char d[64],b[70000];snprintf(d,64,"/tmp/opened.%d",seed);rs=seed*2654435761u|1;mkdir(d,0755);if(chdir(d))abort();mkdir("sub",0755);
  for(int i=0;i<12;i++){char f[16];sprintf(f,"%s%d",i<8?"f":"sub/e",i);int o=open(f,O_WRONLY|O_CREAT|O_TRUNC,0644);long z=(long[]){0,1,4095,4096,4097,20000,65536,69000,3,3,3,3}[i];memset(b,'a'+i,z);for(long k=0;k<z;k+=97)b[k]=rnd(256);if(write(o,b,z)!=z)abort();close(o);}
  for(long s=0;s<steps;s++){
    int f=3+rnd(6),k=rnd(28);long r;char q[16];errno=0;
    switch(k){
      case 0 ... 4:sprintf(q,"f%d",rnd(8));r=open(q,O_RDONLY|(rnd(2)?O_CLOEXEC:0)|(rnd(4)?0:O_NONBLOCK));if(r>8){close(r);}res(r);break;
      case 5:r=open("sub",O_RDONLY|O_DIRECTORY);if(r>8)close(r);res(r);break;
      case 6 ... 9:{long z=(long[]){0,1,100,4096,5000,65536,70000}[rnd(7)];r=read(f,b,z);res(r);if(r>0)add(b,r);break;}
      case 10:r=pread(f,b,rnd(9000),rnd(3)?rnd(70000):-1);res(r);if(r>0)add(b,r);break;
      case 11:case 12:{long o=(long)rnd(80000)-(rnd(3)?0:40000);int w=rnd(4);struct stat t;if(!fstat(f,&t)&&S_ISDIR(t.st_mode)){if(w)break;o=0;}errno=0;r=lseek(f,o,w);res(r);break;} // a position in a directory means what the file system wants
      case 13:{struct stat t;r=fstat(f,&t);res(r);if(!r){add(&t.st_mode,4);if(S_ISREG(t.st_mode))add(&t.st_size,8);}break;}
      case 14:r=fcntl(f,F_GETFD);res(r);break;
      case 15:r=fcntl(f,F_SETFD,rnd(3));res(r);break;
      case 16:r=fcntl(f,F_GETFL);res(r<0?r:r&3);break;
      case 17:r=dup(f);if(r>8)close(r);res(r);break;
      case 18:r=dup2(f,3+rnd(6));res(r);break;
      case 19:case 20:r=close(f);res(r);break;
      case 21:{r=syscall(SYS_getdents64,f,b,(long[]){10,24,48,60,1000}[rnd(5)]);res(r<0?r:r>0);break;}
      case 22:{sprintf(q,"f%d",rnd(8));int o=open(q,O_WRONLY|O_CLOEXEC);r=pwrite(o,&s,rnd(9),rnd(3000));close(o);res(r);break;}
      case 24:case 25:{int m=(int[]){0,3,4,6,8,40}[rnd(6)];r=fcntl(f,rnd(4)?F_DUPFD_CLOEXEC:F_DUPFD,m);res(r);if(r>=0){res(fcntl(r,F_GETFD));res(fcntl(r,F_SETFD,rnd(2)));res(fcntl(r,F_GETFD));res(fcntl(r,F_GETFL)&3);if(rnd(2)){int o=open("f3",O_RDONLY);res(o);close(o);}}if(r>8)close(r);break;}
      case 26:{int h=open("f2",O_RDONLY);res(h);if(h<0)break;r=fcntl(h,F_DUPFD_CLOEXEC,3);res(r);if(rnd(2)){close(h);h=open("nothing",O_RDONLY);res(h);}else{int g=open("f1",O_WRONLY);res(g);close(g);}int g=fcntl(f,F_DUPFD_CLOEXEC,0);res(g);if(g>=0)close(g);if(rnd(2))res(lseek(r,0,1));if(r>=0)close(r);if(h>=0)close(h);break;}
      case 27:{int l=dup(0);res(l);if(l>=0)close(l);break;}
      case 23:if(rnd(8))break;{fflush(stdout);pid_t c=fork();if(!c){int x=0;struct stat t;for(int g=3;g<9;g++)x=x*3+(read(g,b,7)>0)+(!fstat(g,&t)&&S_ISREG(t.st_mode)&&lseek(g,0,1)>9);_exit(x&127);}int st;wait(&st);res(st);break;}
    }
    if(tr&&s>=tr-1)fprintf(stderr,"%ld %d fd %d -> %ld (%d) %lx\n",s,k,f,r,r<0?errno:0,sum);
  }
  // Every directory entry once, with small buffers.
  int f=open("sub",O_RDONLY|O_DIRECTORY),c=0;long r;while((r=syscall(SYS_getdents64,f,b,64))>0)for(long a=0;a<r;a+=*(unsigned short*)(b+a+16))c++;
  printf("seed %d: %016lx, %d entries\n",seed,sum,c);
}
int main(int a,char**v){
  if(a>3&&!strcmp(v[1],"random")){tr=a>4?atoi(v[4]):0;randomly(atoi(v[2]),atol(v[3]));return 0;}
  snprintf(P,64,"/tmp/opened.%d",getpid());double t=1.5;
  race(0,t);race(2,t);fds(t);copies(t);locks(t);race(1,t);unlink(P);return 0;
}
