// Checks for behaviour that is new in the base. Every check prints a line; the exit status is 1 if any failed.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <linux/futex.h>
#include <poll.h>
#include <pthread.h>
#include <sched.h>
#include <signal.h>
#include <stdarg.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/eventfd.h>
#include <sys/mman.h>
#include <sys/prctl.h>
#include <sys/resource.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/time.h>
#include <sys/times.h>
#include <sys/timerfd.h>
#include <sys/ucontext.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#ifndef SS_AUTODISARM
#define SS_AUTODISARM (1u<<31)
#endif
static _Atomic int bad_;
#define CHECK(c,...) do{int ok_=!!(c);if(!ok_)bad_++;char b_[700];int n_=snprintf(b_,300,"%-3s %s",ok_?"ok":"NO",#c);n_+=snprintf(b_+n_,300,"  " __VA_ARGS__);b_[n_++]='\n';if(write(1,b_,n_)<0){}}while(0)
#define DONE() do{fflush(stdout);_exit(bad_?1:0);}while(0)
#define SYS(x) ({long r_=(long)(x);if(r_==-1){printf("NO  setup: %s: %s\n",#x,strerror(errno));fflush(stdout);_exit(3);}r_;})
static inline double now(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec+t.tv_nsec*1e-9;}
static inline double clk(clockid_t c){struct timespec t;if(clock_gettime(c,&t))return -1;return t.tv_sec+t.tv_nsec*1e-9;}
static inline void ms(double m){struct timespec t={(long)(m/1000),(long)((m-(long)(m/1000)*1000)*1e6)};while(nanosleep(&t,&t)&&errno==EINTR);}
static inline void*shm_(size_t n){void*p=mmap(0,n,3,MAP_SHARED|MAP_ANONYMOUS,-1,0);if(p==MAP_FAILED){puts("NO  mmap");exit(3);}return p;}
static inline void*anon(size_t n){void*p=mmap(0,n,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);if(p==MAP_FAILED){puts("NO  mmap");exit(3);}return p;}
static inline pthread_t go(void*(*f)(void*),void*a){pthread_t t;int r=pthread_create(&t,0,f,a);if(r){printf("NO  pthread_create %d\n",r);fflush(stdout);_exit(3);}return t;}
static inline int reap(pid_t p){int s=-1;while(waitpid(p,&s,0)<0&&errno==EINTR);return s;}
static inline long futex(void*a,int op,int v,const struct timespec*t,void*b,int v3){return syscall(SYS_futex,a,op,v,t,b,v3);}
static inline void on(int s,void*f,int fl){struct sigaction a;memset(&a,0,sizeof a);a.sa_sigaction=(void(*)(int,siginfo_t*,void*))f;a.sa_flags=fl|SA_SIGINFO;sigaction(s,&a,0);}
static inline void burn(double s){double e=now()+s;while(now()<e);}
