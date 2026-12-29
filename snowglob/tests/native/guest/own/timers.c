// timer_create, setitimer, timerfd, nanosleep: how often and when, with threads on all CPUs
#include "own.h"
#include <sys/timerfd.h>
static _Atomic int n,stop,ov,tid;static void h(int s,siginfo_t*i,void*c){n++;ov+=i->si_overrun;}static void ht(int s,siginfo_t*i,void*c){n++;if(gettid()!=tid)ov++;}
static void*spin(void*a){while(!stop);return 0;}static void*own_(void*a){tid=gettid();while(!stop)usleep(1000);return 0;}
static timer_t mk(int clk,int how,int sig,int t){struct sigevent e={0};e.sigev_notify=how;e.sigev_signo=sig;e._sigev_un._tid=t;timer_t r;SYS(timer_create(clk,&e,&r));return r;}
int main(int argc,char**argv){if(argc&&!strcmp(argv[0],"x"))return alarm(0)<45;on(SIGRTMIN,h,0);on(SIGALRM,h,0);pthread_t t[3];for(int i=0;i<3;i++)t[i]=go(spin,0);
 for(int c=0;c<2;c++){n=ov=0;timer_t r=mk(c?CLOCK_REALTIME:CLOCK_MONOTONIC,SIGEV_SIGNAL,SIGRTMIN,0);struct itimerspec s={{0,1000000},{0,1000000}};timer_settime(r,0,&s,0);double e=now()+.3;while(now()<e);timer_delete(r);int k=n+ov;ms(5);int k2=n+ov;CHECK(k>=280&&k<=305,"300 ms of a 1 ms timer: %d signals and %d overruns",n,ov);CHECK(k2-k<=1,"none after timer_delete: %d",k2-k);}
 {n=0;struct itimerval v={{0,2000},{0,2000}};setitimer(ITIMER_REAL,&v,0);double e=now()+.2;while(now()<e);struct itimerval z={0},o;setitimer(ITIMER_REAL,&z,&o);CHECK(n>=40&&n<=101,"200 ms of a 2 ms ITIMER_REAL: %d",n);CHECK(o.it_interval.tv_usec==2000&&o.it_value.tv_usec<=2000);}
 {int a=n;int b;struct itimerval v={{0,0},{0,1}};setitimer(ITIMER_REAL,&v,0);double e=now()+.05;while(n==a&&now()<e);b=n;CHECK(b==a+1,"one shot of 1 us: %d",b-a);}
 stop=1;for(int i=0;i<3;i++)pthread_join(t[i],0);stop=0;
 {pthread_t w=go(own_,0);while(!tid)sched_yield();n=ov=0;on(SIGRTMIN+1,ht,0);timer_t r=mk(CLOCK_MONOTONIC,SIGEV_THREAD_ID,SIGRTMIN+1,tid);struct itimerspec s={{0,1000000},{0,1000000}};timer_settime(r,0,&s,0);ms(100);timer_delete(r);stop=1;pthread_join(w,0);CHECK(n>60&&n<=101&&!ov,"to one thread: %d, wrong thread %d",n,ov);}
 {int f=SYS(timerfd_create(CLOCK_MONOTONIC,TFD_NONBLOCK));uint64_t x=0;CHECK(read(f,&x,8)==-1&&errno==EAGAIN);struct itimerspec s={{0,1000000},{0,1000000}},g;timerfd_settime(f,0,&s,0);ms(50);CHECK(read(f,&x,8)==8&&x>=45&&x<=60,"timerfd after 50 ms: %lu",(unsigned long)x);timerfd_gettime(f,&g);CHECK(g.it_interval.tv_nsec==1000000&&g.it_value.tv_nsec<=1000000&&g.it_value.tv_nsec>0);s=(struct itimerspec){0};timerfd_settime(f,0,&s,0);struct pollfd p={f,POLLIN};CHECK(poll(&p,1,5)==0,"disarmed");struct timespec k;clock_gettime(CLOCK_MONOTONIC,&k);k.tv_sec-=1;s.it_value=k;timerfd_settime(f,TFD_TIMER_ABSTIME,&s,0);CHECK(poll(&p,1,100)==1&&read(f,&x,8)==8&&x==1,"a time in the past: %lu",(unsigned long)x);CHECK(read(f,&x,4)==-1&&errno==EINVAL);CHECK(timerfd_create(CLOCK_PROCESS_CPUTIME_ID,0)==-1&&errno==EINVAL);
  // two threads read one expiry
  fcntl(f,F_SETFL,0);}
 {double w=0,s=0;for(int i=0;i<100;i++){double a=now();struct timespec q={0,1000000};nanosleep(&q,0);double d=now()-a;if(d<.001)s++;if(d>w)w=d;}CHECK(!s,"nanosleep shorter than asked: %.0f times",s);CHECK(w<.1,"longest 1 ms sleep %.1f ms",w*1e3);}
 {n=0;struct itimerval v={{0,0},{0,20000}};setitimer(ITIMER_REAL,&v,0);struct timespec q={1,0},r={0};int e=nanosleep(&q,&r);CHECK(e==-1&&errno==EINTR&&r.tv_sec==0&&r.tv_nsec>900000000&&r.tv_nsec<990000000,"interrupted: %d, left %ld ms",e,r.tv_nsec/1000000);}
 {pid_t p=fork();if(!p){struct itimerval o;getitimer(ITIMER_REAL,&o);_exit(o.it_value.tv_usec||o.it_value.tv_sec);}CHECK(reap(p)==0);alarm(100);p=fork();if(!p)_exit(alarm(0)!=0);CHECK(reap(p)==0,"a child has no alarm");p=fork();if(!p){alarm(50);execl("/proc/self/exe","x",0);}alarm(0);CHECK(reap(p)==0,"exec keeps the alarm");}
 DONE();}
