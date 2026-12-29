// Guest side of the micro tests: mt MODE UNITS MS. Prints operations per second, all units together.
#define _GNU_SOURCE
#include <linux/futex.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
static double now(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec+t.tv_nsec/1e9;}
static volatile int halt;static long done[64][16];static int A[64][32];static pthread_mutex_t M=PTHREAD_MUTEX_INITIALIZER;static volatile long shared_;
static long fut(int*a,int op,int v){return syscall(SYS_futex,a,op|FUTEX_PRIVATE_FLAG,v,0,0,0);}
static void wait_(int*a,int v){int x;while((x=__atomic_load_n(a,__ATOMIC_ACQUIRE))!=v){fut(a,FUTEX_WAIT,x);}}
static void set_(int*a,int v){__atomic_store_n(a,v,__ATOMIC_RELEASE);fut(a,FUTEX_WAKE,1);}
struct a{int i,side,r,w;};
static void*ping(void*x){struct a*p=x;int*w=A[p->i];if(p->side)for(;;){wait_(w,1);set_(w,0);}while(!halt){set_(w,1);wait_(w,0);done[p->i][0]++;}return 0;}
static void*mutex(void*x){struct a*p=x;while(!halt){pthread_mutex_lock(&M);for(int i=0;i<20;i++)shared_++;pthread_mutex_unlock(&M);for(volatile int i=0;i<200;i++);done[p->i][0]++;}return 0;}
static void*mem(void*x){struct a*p=x;while(!halt){char*m=mmap(0,16*4096,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);for(int i=0;i<16;i++)m[i*4096]=1;munmap(m,16*4096);done[p->i][0]++;}return 0;}
static void*cpu(void*x){struct a*p=x;while(!halt){for(volatile int i=0;i<100000;i++);done[p->i][0]++;}return 0;}
static void*call(void*x){struct a*p=x;while(!halt){syscall(SYS_getppid);done[p->i][0]++;}return 0;}
// snap: threads keep invariants over several pages, private and under locks; the end checks them all.
static pthread_mutex_t L[8]={[0 ... 7]=PTHREAD_MUTEX_INITIALIZER};static long tot[8][512]__attribute__((aligned(4096))),pg[64][4][512]__attribute__((aligned(4096)));static volatile long bad;
static void*snap(void*x){struct a*p=x;int i=p->i,q[2];pipe(q);while(!halt){long c=done[i][0]+1;pthread_mutex_lock(&L[i%8]);long*t=tot[i%8];if(t[0]!=t[511])bad++;t[0]++;t[511]++;pthread_mutex_unlock(&L[i%8]);
  for(int k=0;k<4;k++){if(pg[i][k][5]!=c-1)bad++;pg[i][k][5]=c;}
  if(c%16==0){long r=0;write(q[1],&c,8);read(q[0],&r,8);if(r!=c)bad++;}
  if(c%4096==0){char*m=mmap(0,65536,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);for(int k=0;k<16;k++){if(m[k<<12])bad++;m[k<<12]=1;}munmap(m,65536);}
  if(i>=8&&c%8==0)usleep(500);done[i][0]=c;}return 0;}
static int snapmain(int u,double secs){pthread_t t[64];static struct a s[64];for(int i=0;i<u;i++){s[i].i=i;pthread_create(&t[i],0,snap,&s[i]);}usleep(secs*1e6);halt=1;for(int i=0;i<u;i++)pthread_join(t[i],0);
 long z=0,l=0;for(int i=0;i<u;i++)z+=done[i][0];for(int i=0;i<8;i++)l+=tot[i][0];printf("%s threads %d rounds %ld bad %ld\n",z==l&&!bad?"ok":"WRONG",u,z,bad);return z!=l||bad;}
int main(int n,char**a){const char*m=a[1];int u=atoi(a[2]);double secs=atoi(a[3])/1e3;if(!strcmp(m,"snap"))return snapmain(u,secs);pthread_t t;static struct a s[128];
 if(!strcmp(m,"pipe")){ // processes
  long*c=mmap(0,8192,3,MAP_SHARED|MAP_ANONYMOUS,-1,0);
  for(int i=0;i<u;i++){int p[2],q[2];pipe(p);pipe(q);char b=1;if(!fork()){close(p[1]);close(q[0]);while(read(p[0],&b,1)==1)write(q[1],&b,1);_exit(0);}
   if(!fork()){close(p[0]);close(q[1]);double e=now()+secs;while(now()<e)for(int k=0;k<20;k++){write(p[1],&b,1);read(q[0],&b,1);c[i*8]++;}_exit(0);}
   close(p[0]);close(p[1]);close(q[0]);close(q[1]);}
  while(wait(0)>0);long z=0;for(int i=0;i<u;i++)z+=c[i*8];printf("%.0f\n",z/secs);return 0;}
 void*(*f)(void*)=!strcmp(m,"futex")?ping:!strcmp(m,"mutex")?mutex:!strcmp(m,"mem")?mem:!strcmp(m,"call")?call:cpu;
 double b=now();for(int i=0;i<u;i++){s[i]=(struct a){i,0};pthread_create(&t,0,f,&s[i]);if(f==ping){s[64+i]=(struct a){i,1};pthread_create(&t,0,f,&s[64+i]);}}
 usleep(secs*1e6);halt=1;long z=0;for(int i=0;i<u;i++)z+=done[i][0];printf("%.0f\n",z/(now()-b));fflush(stdout);_exit(0);}
