// hog NAME: one call that works as long as it can. Prints how long it took; pk prints how long our kernel's lock was held.
#define _GNU_SOURCE
#include <errno.h>
#include <dirent.h>
#include <fcntl.h>
#include <poll.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/sendfile.h>
#include <sys/syscall.h>
#include <sys/uio.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#include <linux/futex.h>
#include <sys/stat.h>
#define M (1l<<20)
#define A(n) mmap(0,n,3,MAP_PRIVATE|MAP_ANONYMOUS|MAP_NORESERVE,-1,0)
static double now(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec*1e3+t.tv_nsec/1e6;}
static char*touched(long n){char*p=A(n);if(p==MAP_FAILED){perror("mmap");exit(1);}for(long i=0;i<n;i+=4096)p[i]=1;return p;}
static int big(long n){int f=open("/tmp/big",O_CREAT|O_RDWR|O_TRUNC,0600);char*b=touched(M);for(long i=0;i<n;i+=M)if(write(f,b,M)!=M){perror("write");exit(1);}lseek(f,0,0);return f;}
static int w0;static void*sleeper(void*x){syscall(SYS_futex,&w0,FUTEX_WAIT_PRIVATE,0,0,0,0);return 0;}
int main(int c,char**v){double t;long r=0;char*m=v[1];
#define IS(s) if(!strcmp(m,s))
#define T(x) do{t=now();r=(long)(x);t=now()-t;}while(0)
  IS("munmap"){char*p=touched(1024*M);T(munmap(p,1024*M));}
  IS("dontneed"){char*p=touched(1024*M);T(madvise(p,1024*M,MADV_DONTNEED));}
  IS("populate"){T(mmap(0,1024*M,3,MAP_PRIVATE|MAP_ANONYMOUS|MAP_POPULATE,-1,0));}
  IS("protect"){char*p=touched(1024*M);T(mprotect(p,1024*M,1));}
  IS("mremap"){char*p=touched(1024*M);char*q=A(2048*M);T(mremap(p,1024*M,1024*M,MREMAP_MAYMOVE|MREMAP_FIXED,q));}
  IS("vmas"){char*p=A(60000l*8192);for(long i=0;i<30000;i++)mprotect(p+i*8192,4096,1);T(munmap(p,60000l*8192));}
  IS("fork"){touched(1024*M);int p;T(p=fork());if(!p)_exit(0);wait(0);}
  IS("forkholes"){char*p=A(65536*M);for(long i=0;i<65536;i++)p[i*M]=1;int k;T(k=fork());if(!k)_exit(0);wait(0);}
  IS("write"){char*p=touched(512*M);int f=open("/tmp/big",O_CREAT|O_RDWR|O_TRUNC,0600);T(write(f,p,512*M));}
  IS("read"){int f=big(512*M);char*p=A(512*M);T(read(f,p,512*M));}
  IS("readv"){int f=big(M);struct iovec*o=A(1024*sizeof*o);char*p=touched(M);for(int i=0;i<1024;i++)o[i]=(struct iovec){p,M};int d=open("/dev/zero",0);T(readv(d,o,1024));}
  IS("random"){char*p=touched(256*M);T(syscall(SYS_getrandom,p,256*M,0));}
  IS("sendfile"){int f=big(512*M),g=open("/tmp/b2",O_CREAT|O_RDWR|O_TRUNC,0600);T(sendfile(g,f,0,512*M));}
  IS("copyrange"){int f=big(512*M),g=open("/tmp/b2",O_CREAT|O_RDWR|O_TRUNC,0600);T(copy_file_range(f,0,g,0,512*M,0));}
  IS("unlink"){int f=big(1024*M);unlink("/tmp/big");T(close(f));}
  IS("truncate"){int f=big(1024*M);T(ftruncate(f,0));}
  IS("dents"){mkdir("/tmp/d",0700);chdir("/tmp/d");char n[16];for(int i=0;i<200000;i++){sprintf(n,"%d",i);close(open(n,O_CREAT|O_WRONLY,0600));}int f=open(".",O_DIRECTORY);char*b=touched(16*M);T(syscall(SYS_getdents64,f,b,16*M));}
  IS("poll"){struct pollfd*q=A(1000000*sizeof*q);int f=open("/dev/null",O_RDWR);for(int i=0;i<1000000;i++)q[i]=(struct pollfd){i%2?f:-1,0};T(poll(q,1000,0));T(poll(q,1000000,0));if(r<0)r=-errno;}
  IS("threads"){pthread_attr_t a;pthread_attr_init(&a);pthread_attr_setstacksize(&a,16384);int n=0;pthread_t x;int p=fork();if(!p){while(n<10000&&!pthread_create(&x,&a,sleeper,0))n++;fprintf(stderr,"%d threads\n",n);usleep(100000);syscall(SYS_exit_group,0);}T(waitpid(p,0,0));}
  IS("futex"){pthread_attr_t a;pthread_attr_init(&a);pthread_attr_setstacksize(&a,16384);int n=0;pthread_t x;while(n<10000&&!pthread_create(&x,&a,sleeper,0))n++;fprintf(stderr,"%d threads\n",n);usleep(100000);T(syscall(SYS_futex,&w0,FUTEX_WAKE_PRIVATE,100000,0,0,0));}
  IS("maps"){char*p=A(60000l*8192);for(long i=0;i<30000;i++)mprotect(p+i*8192,4096,1);int f=open("/proc/self/maps",0);char*b=touched(4*M);T(read(f,b,4*M));}
  IS("path"){char*b=calloc(1,8192);for(int i=0;i<2040;i++)strcat(b+i*2,"./");symlink(b,"/tmp/l0");for(int i=1;i<39;i++){char*q=calloc(1,8192);memcpy(q,b,4000);sprintf(q+4000,"/tmp/l%d",i-1);char n[16];sprintf(n,"/tmp/l%d",i);symlink(q,n);}T(access("/tmp/l38",0));}
  IS("exec"){char**a=calloc(1100,8);char*s=malloc(120000);memset(s,'x',119999);s[119999]=0;for(int i=0;i<1000;i++)a[i]=s;int k;T((k=fork())||(execv("/bin/true",a),_exit(errno),0));int st;waitpid(k,&st,0);r=st;}
  IS("exit"){int k=fork();if(!k){touched(1024*M);_exit(0);}T(waitpid(k,0,0));}
  printf("%-10s %9.1f ms = %ld%s%s\n",m,t,r,r==-1?" ":"",r==-1?strerror(errno):"");return 0;}
