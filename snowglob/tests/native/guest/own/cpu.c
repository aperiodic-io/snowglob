// CPU time: per thread and per process, of threads that run at the same time; timers on it
#include "own.h"
static volatile int stop;static _Atomic int up,prof[4],vt;static __thread int me=-1;
static void*w(void*a){me=(long)a;up++;while(!stop);double*r=malloc(8);*r=clk(CLOCK_THREAD_CPUTIME_ID);return r;}
static void ph(int s,siginfo_t*i,void*c){if(me>=0)prof[me]++;else vt++;}
static _Atomic int cn;static siginfo_t ci;static void ch(int s,siginfo_t*i,void*c){cn++;ci=*i;}
int main(){int n=sysconf(_SC_NPROCESSORS_ONLN);if(n>4)n=4;
 {double t0=clk(CLOCK_THREAD_CPUTIME_ID),p0=clk(CLOCK_PROCESS_CPUTIME_ID);ms(200);double t=clk(CLOCK_THREAD_CPUTIME_ID)-t0,p=clk(CLOCK_PROCESS_CPUTIME_ID)-p0;CHECK(t<.05&&p<.05,"asleep for 200 ms: thread %.0f ms, process %.0f",t*1e3,p*1e3);}
 pthread_t t[4];double p0=clk(CLOCK_PROCESS_CPUTIME_ID),w0=now();for(long i=0;i<n;i++)t[i]=go(w,(void*)i);ms(400);
 clockid_t c;pthread_getcpuclockid(t[0],&c);double o0=clk(c),m0=clk(CLOCK_THREAD_CPUTIME_ID),q0=clk(CLOCK_PROCESS_CPUTIME_ID),x0=now();ms(300);double o=clk(c)-o0,m=clk(CLOCK_THREAD_CPUTIME_ID)-m0,q=clk(CLOCK_PROCESS_CPUTIME_ID)-q0,x=now()-x0;
 CHECK(m<x*.3,"this thread slept, its clock went %.0f of %.0f ms",m*1e3,x*1e3);CHECK(o<x*1.1&&o>x*.4,"another thread ran: its clock went %.0f of %.0f ms",o*1e3,x*1e3);CHECK(q<x*n*1.1&&q>x*n*.4,"the process: %.0f of %d x %.0f ms",q*1e3,n,x*1e3);
 {struct rusage a,b;getrusage(RUSAGE_THREAD,&a);ms(100);getrusage(RUSAGE_THREAD,&b);double d=b.ru_utime.tv_sec-a.ru_utime.tv_sec+(b.ru_utime.tv_usec-a.ru_utime.tv_usec)*1e-6;CHECK(d<.05,"RUSAGE_THREAD of a sleeping thread went %.0f ms in 100",d*1e3);}
 {double last=0;int back=0;for(int i=0;i<50000;i++){double v=clk(CLOCK_PROCESS_CPUTIME_ID);if(v<last)back++;last=v;}CHECK(!back,"the process clock went back %d times",back);}
 {struct sigaction a={0};on(SIGPROF,ph,SA_RESTART);struct itimerval it={{0,10000},{0,10000}};double p=clk(CLOCK_PROCESS_CPUTIME_ID);setitimer(ITIMER_PROF,&it,0);ms(1000);memset(&it,0,sizeof it);setitimer(ITIMER_PROF,&it,0);p=clk(CLOCK_PROCESS_CPUTIME_ID)-p;int s=vt;for(int i=0;i<n;i++)s+=prof[i];CHECK(s>p*100*.5&&s<p*100*1.6,"ITIMER_PROF at 100 per second of CPU time: %d signals in %.2f s of CPU time (%d threads)",s,p,n);
  int z=0;for(int i=0;i<n;i++)z+=prof[i]>s/n/5;CHECK(z>=n,"profile: %d %d %d %d, sleeping main %d",prof[0],prof[1],prof[2],prof[3],vt);}
 stop=1;double sum=0;for(int i=0;i<n;i++){double*r;pthread_join(t[i],(void**)&r);sum+=*r;}double p=clk(CLOCK_PROCESS_CPUTIME_ID)-p0;CHECK(p>sum*.9&&p<sum*1.3+.6,"sum of threads %.2f, process %.2f, wall %.2f",sum,p,now()-w0);
 {on(SIGUSR1,ch,SA_RESTART);timer_t T;struct sigevent e={.sigev_notify=SIGEV_SIGNAL,.sigev_signo=SIGUSR1};e.sigev_value.sival_int=77;CHECK(timer_create(CLOCK_PROCESS_CPUTIME_ID,&e,&T)==0);struct itimerspec i={{0,0},{0,100000000}};timer_settime(T,0,&i,0);ms(300);CHECK(cn==0,"a timer on CPU time must not run while we sleep");double z=now();while(!cn&&now()-z<3);CHECK(cn==1&&now()-z<.5&&now()-z>.05,"and fires after 100 ms of work: %.0f ms",(now()-z)*1e3);CHECK(ci.si_code==SI_TIMER&&ci.si_value.sival_int==77);timer_delete(T);
  cn=0;CHECK(timer_create(CLOCK_THREAD_CPUTIME_ID,&e,&T)==0);timer_settime(T,0,&i,0);ms(300);CHECK(cn==0,"the same for the thread's clock");z=now();while(!cn&&now()-z<3);CHECK(cn==1&&now()-z<.5&&now()-z>.05);timer_delete(T);}
 {pid_t k=fork();if(!k){burn(.3);_exit(0);}struct rusage r;int s;wait4(k,&s,0,&r);double d=r.ru_utime.tv_sec+r.ru_stime.tv_sec+(r.ru_utime.tv_usec+r.ru_stime.tv_usec)*1e-6;CHECK(d>.15&&d<.4,"wait4: the child used %.0f ms of 300",d*1e3);struct tms a;times(&a);CHECK(a.tms_cutime+a.tms_cstime>10,"times: %ld ticks",a.tms_cutime+a.tms_cstime);}
 {pid_t k=fork();if(!k){struct rlimit r={1,2};setrlimit(RLIMIT_CPU,&r);burn(8);_exit(0);}double z=now();int s=reap(k);CHECK(WIFSIGNALED(s)&&WTERMSIG(s)==SIGXCPU,"RLIMIT_CPU 1 s: status %x after %.1f s",s,now()-z);}
 {struct timespec q={0,1000};CHECK(clock_nanosleep(CLOCK_THREAD_CPUTIME_ID,0,&q,0)==EINVAL);}
 DONE();}
