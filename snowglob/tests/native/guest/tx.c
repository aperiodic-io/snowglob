// The calls of one pgbench transaction (select by key, one client), without the database. tx CPU: pin natively; -1: do not.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <sched.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
static double now(void){struct timespec t;clock_gettime(1,&t);return t.tv_sec*1e6+t.tv_nsec/1e3;}
static char b[8192];static int f,s[2],ep;static struct epoll_event ev;
static void pid(void){syscall(SYS_getppid);}
static void seek(void){lseek(f,0,2);}
static void again(void){recv(s[0],b,8192,0);}
static void both(void){send(s[0],b,64,0);recv(s[1],b,8192,0);}
static void epo(void){epoll_pwait(ep,&ev,1,-1,0);}
static void rd(void){pread(f,b,8192,8192);}
static void small(void){void*p=mmap(0,28672,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);*(volatile char*)p=1;munmap(p,28672);}
static void trap2(void){void*p=mmap(0,4096,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);munmap(p,4096);}   // two calls that the worker answers itself
static double one(void(*g)(void)){double best=1e9;for(int r=0;r<5;r++){long n=0;double t=now(),e;do{for(int i=0;i<200;i++)g();n+=200;}while((e=now())<t+40000);if((e-t)/n<best)best=(e-t)/n;}return best;}
// full: all calls of the trace. few: only those that must wait for the other side, and the sends.
static double talk(int full){int v[2];socketpair(1,SOCK_STREAM|(full==1?SOCK_NONBLOCK:0),0,v);int p=fork();
  if(!p){int e=epoll_create1(0);struct epoll_event x={EPOLLIN,{0}};epoll_ctl(e,EPOLL_CTL_ADD,v[1],&x);
    for(long k=0;;){if(k<=0){if(full==1)epoll_pwait(e,&x,1,-1,0);k=recv(v[1],b,8192,0);}if(k<=1)_exit(0);
      if(full==1){seek();seek();small();}if(full==2)trap2(),trap2(),small();send(v[1],b,66,0);k=full==1?recv(v[1],b,8192,0):0;}}   // it may be the next request already
  struct pollfd q={v[0],POLLIN,0};double t=0;long n=0;
  for(int i=0;;i++){if(i==500)t=now();send(v[0],b,63,0);if(full!=1||recv(v[0],b,8192,0)<0){if(full==1)ppoll(&q,1,0,0);if(full==2)trap2();recv(v[0],b,8192,0);}if(i>500&&i%64==0&&now()>t+500000){n=i-500;break;}}
  double r=(now()-t)/n;send(v[0],b,1,0);kill(p,9);waitpid(p,0,0);return r;}
int main(int n,char**a){int c=atoi(a[1]);if(c>=0){cpu_set_t m;CPU_ZERO(&m);CPU_SET(c,&m);sched_setaffinity(0,sizeof m,&m);}
  f=open("/tmp/txf",O_RDWR|O_CREAT|O_TRUNC,0600);ftruncate(f,1<<20);for(int i=0;i<128;i++)pwrite(f,b,8192,i*8192);
  socketpair(1,SOCK_STREAM|SOCK_NONBLOCK,0,s);ep=epoll_create1(0);struct epoll_event x={EPOLLIN,{0}};
  for(int i=0;i<200;i++)small();
  printf("null call %.2f\nlseek to the end %.2f\nrecv, nothing there %.2f\nsend and recv of 64 bytes %.2f\n",one(pid),one(seek),one(again),one(both));
  int v[2];socketpair(1,SOCK_STREAM,0,v);epoll_ctl(ep,EPOLL_CTL_ADD,v[1],&x);send(v[0],b,1,0);
  printf("epoll, ready %.2f\npread 8 KiB %.2f\nmmap, touch, munmap 28 KiB %.2f\n",one(epo),one(rd),one(small));
  printf("mmap, munmap 4 KiB %.2f\nwhole exchange %.2f\nonly send and blocking recv %.2f\nthese four, the other calls answered in the worker %.2f\n",one(trap2),talk(1),talk(0),talk(2));return 0;}
