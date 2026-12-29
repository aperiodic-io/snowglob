// Calls that copy much are done in steps inside our kernel. The program must not notice: whole results also under a storm of signals,
// nothing read twice by two readers of one descriptor, no harm if another thread closes or replaces the descriptor meanwhile.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/random.h>
#include <sys/resource.h>
#include <sys/sendfile.h>
#include <sys/time.h>
#include <sys/uio.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#define M (1l<<20)
#define N (37*M+4567)
static int bad;static volatile long hits;static volatile int halt;static char*src,*dst;
static void h(int s){hits++;}
#define IS(e,w) do{long got_=(e);if(got_!=(long)(w)){bad++;printf("  %s = %ld, not %ld, %s\n",#e,got_,(long)(w),strerror(errno));}}while(0)
static int fd(int fl){unlink("/tmp/st");return open("/tmp/st",O_RDWR|O_CREAT|fl,0600);}
static int same(long n){int r=!memcmp(src,dst,n);memset(dst,0,N+M);return r;}
static int share;static volatile unsigned char*seen;
static void*sharer(void*x){char*b=malloc(5*M);long n;while((n=read(share,b,5*M))>0)for(long i=0;i+8<=n;i+=4096){long p=*(long*)(b+i);__sync_fetch_and_add(&seen[p/4096],1);}free(b);return 0;}
static int vic;static void*closer(void*x){while(!halt){int f=open("/dev/null",O_RDWR);dup2(f,vic);close(f);usleep(300);int g=open("/tmp/st",O_RDWR);if(g!=vic){dup2(g,vic);close(g);}usleep(300);}return 0;}
int main(void){src=mmap(0,N+M,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);dst=mmap(0,N+M,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);
  for(long i=0;i<(N+M)/8;i++)((long*)src)[i]=i*0x9E3779B97F4A7C15ul;
  struct sigaction a={.sa_handler=h};sigaction(SIGALRM,&a,0);struct itimerval it={{0,200},{0,200}};setitimer(ITIMER_REAL,&it,0);
  long sz[]={1,M-1,M,M+1,2*M,8*M,8*M+1,N};
  for(int k=0;k<8;k++){long n=sz[k];int f=fd(0);IS(write(f,src+1,n),n);IS(lseek(f,0,1),n);IS(pread(f,dst+1,n,0),n);dst[0]=src[0];IS(same(n+1),1);
    lseek(f,0,0);IS(read(f,dst,n+M),n);IS(read(f,dst,1),0);IS(!memcmp(dst,src+1,n),1);memset(dst,0,N+M);
    IS(pwrite(f,src,n,777),n);IS(pread(f,dst,n,777),n);IS(same(n),1);IS(lseek(f,0,1),n);close(f);
    f=fd(O_APPEND);IS(write(f,"ab",2),2);IS(write(f,src,n),n);IS(pread(f,dst,n,2),n);IS(same(n),1);
    struct iovec v[3]={{src,n/3},{src+n/3,n/2},{src+n/3+n/2,n-n/3-n/2}},w[2]={{dst,n/5},{dst+n/5,n-n/5}};unlink("/tmp/st2");int g=open("/tmp/st2",O_RDWR|O_CREAT|O_TRUNC,0600);
    IS(writev(g,v,3),n);lseek(g,0,0);IS(readv(g,w,2),n);IS(same(n),1);
    sigset_t al;sigemptyset(&al);sigaddset(&al,SIGALRM);sigprocmask(SIG_BLOCK,&al,0);   // Linux ends these two early at a signal
    long o=0;ftruncate(f,0);close(f);f=fd(0);IS(sendfile(f,g,&o,n),n);IS(o,n);IS(pread(f,dst,n,0),n);IS(same(n),1);
    long p=0,q=5;IS(copy_file_range(g,&p,f,&q,n,0),n);IS(pread(f,dst,n,5),n);IS(same(n),1);close(f);close(g);sigprocmask(SIG_UNBLOCK,&al,0);
    int z=open("/dev/zero",0);memset(dst,1,n);long y=read(z,dst,n);IS(y>0&&y<=n,1);int nz=0;for(long i=0;i<y;i++)nz|=dst[i];IS(nz,0);close(z);
    y=getrandom(dst,n,0);IS(y>0&&y<=n,1);if(n>M){int zeros=0;for(long i=0;i+8<y;i+=8)zeros+=!*(long*)(dst+i);IS(zeros,0);}memset(dst,0,N+M);}
  long storm=hits;                                                         // a limit in the middle, an unmapped end
  {int f=fd(0);struct rlimit l={5*M+3,RLIM_INFINITY},old;getrlimit(RLIMIT_FSIZE,&old);l.rlim_max=old.rlim_max;setrlimit(RLIMIT_FSIZE,&l);IS(write(f,src,9*M),5*M+3);setrlimit(RLIMIT_FSIZE,&old);close(f);
   char*e=mmap(0,8*M,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);memset(e,7,8*M);munmap(e+4*M,4*M);f=fd(0);IS(write(f,e,8*M),4*M);IS(pread(f,e,8*M,0),4*M);IS(write(f,e+4*M,10),-1);close(f);}
  it=(struct itimerval){0};setitimer(ITIMER_REAL,&it,0);
  {int f=fd(0);long pages=16384;for(long i=0;i<pages;i++)*(long*)(src+(i%256)*4096)=i*4096,(i%256==255)&&write(f,src,M);lseek(f,0,0);share=f;seen=calloc(pages,1);
   pthread_t t[4];for(int i=0;i<4;i++)pthread_create(&t[i],0,sharer,0);for(int i=0;i<4;i++)pthread_join(t[i],0);long miss=0;for(long i=0;i<pages;i++)miss+=seen[i]!=1;IS(miss,0);close(f);}
  {vic=fd(0);write(vic,src,8*M);pthread_t t;pthread_create(&t,0,closer,0);double e=time(0)+2;while(time(0)<e){long r=pread(vic,dst,8*M,0);if(r!=8*M&&r!=0&&!(r>0&&r%M==0)){bad++;printf("  pread %ld\n",r);}
     r=pwrite(vic,src,8*M,0);if(r!=8*M&&!(r>0&&r%M==0)){bad++;printf("  pwrite %ld %s\n",r,strerror(errno));}}halt=1;pthread_join(t,0);}
  {int z=open("/dev/zero",0);IS(read(z,dst,N),N);IS(getrandom(dst,N,0),N);close(z);}
  {int p=fork();if(!p){int z=open("/dev/zero",0);for(;;)read(z,dst,N);}usleep(20000);struct timespec x,y;clock_gettime(CLOCK_MONOTONIC,&x);kill(p,9);int st;waitpid(p,&st,0);clock_gettime(CLOCK_MONOTONIC,&y);IS(st,9);}
  printf("%s steps: %ld signals in between, %d bad\n",bad||storm<20?"WRONG":"ok",storm,bad);return bad!=0;}
