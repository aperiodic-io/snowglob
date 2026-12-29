// timeout: 60
// fork, vfork and exec from processes with threads that run on other CPUs; threads in the child; exec from a second thread
#include "own.h"
#include <spawn.h>
#include <malloc.h>
static _Atomic int stop,lk;static long a[512]__attribute__((aligned(4096))),b[512]__attribute__((aligned(4096)));static _Atomic long done;
static void*pair(void*x){for(long i=1;!stop;i++){a[0]=i;asm volatile("":::"memory");b[0]=i;}return 0;}
static void*al(void*x){while(!stop){void*p[50];for(int i=0;i<50;i++){p[i]=malloc(i*97+1);memset(p[i],i,i*97+1);}for(int i=0;i<50;i++)free(p[i]);}return 0;}
static void*sp(void*x){extern char**environ;long bad=0;for(int i=0;i<60;i++){pid_t p;char v[16];sprintf(v,"%d",i%100);char*g[]={"/proc/self/exe","code",v,0};if(posix_spawn(&p,"/proc/self/exe",0,0,g,environ)){bad++;continue;}int s=reap(p);if(!WIFEXITED(s)||WEXITSTATUS(s)!=i%100)bad++;}return(void*)bad;}
static void*spin(void*x){for(;;)done++;}static void*ex(void*x){char*g[]={"/proc/self/exe","after",x,0};execv(g[0],g);_exit(99);}
static void*inc(void*x){for(int i=0;i<1000;i++)done++;return 0;}
int main(int n,char**v){
 if(n>2&&!strcmp(v[1],"code"))_exit(atoi(v[2]));
 if(n>2&&!strcmp(v[1],"after")){int t=0;FILE*f=fopen("/proc/self/status","r");char l[200];while(fgets(l,200,f))if(!strncmp(l,"Threads:",8))t=atoi(l+8);_exit(getpid()==atoi(v[2])&&gettid()==getpid()&&t==1?7:8);}
 {pthread_t t=go(pair,0);int bad=0;for(int i=0;i<300;i++){pid_t p=fork();if(!p){long y=b[0],x=a[0];_exit(x<y||x>y+1);}bad+=reap(p)!=0;}stop=1;pthread_join(t,0);CHECK(!bad,"%d of 300 children saw the writes of another thread in the wrong order",bad);}
 {stop=0;pthread_t t[3];for(int i=0;i<3;i++)t[i]=go(al,0);int bad=0;for(int i=0;i<150;i++){pid_t p=fork();if(!p){alarm(10);al((stop=1,(void*)0));void*q=malloc(100000);memset(q,1,100000);free(q);done=0;pthread_t u[2];for(int k=0;k<2;k++)u[k]=go(inc,0);for(int k=0;k<2;k++)pthread_join(u[k],0);_exit(done!=2000);}bad+=reap(p)!=0;}stop=1;for(int i=0;i<3;i++)pthread_join(t[i],0);CHECK(!bad,"%d of 150 children could not use malloc and threads",bad);}
 {pthread_t t[4];long bad=0;for(int i=0;i<4;i++)t[i]=go(sp,0);for(int i=0;i<4;i++){void*r;pthread_join(t[i],&r);bad+=(long)r;}CHECK(!bad,"posix_spawn from 4 threads at a time: %ld of 240 wrong",bad);}
 {int bad=0,w=0;for(int i=0;i<80;i++){pid_t p=fork();if(!p){char s[16];sprintf(s,"%d",getpid());for(int k=0;k<3;k++)go(spin,0);while(!done);if(i%2)ex(s);go(ex,s);for(;;)done++;}int s=reap(p);if(!WIFEXITED(s)||WEXITSTATUS(s)!=7)bad++,w=s;}CHECK(!bad,"exec with 3 threads spinning, half from a second thread: %d of 80 wrong, last %x",bad,w);}
 {int bad=0;for(int i=0;i<150;i++){pid_t p=fork();if(!p){for(int k=0;k<3;k++)go(spin,0);while(!done);_exit(i%100);}int s=reap(p);bad+=!WIFEXITED(s)||WEXITSTATUS(s)!=i%100;}CHECK(!bad,"exit_group with threads spinning: %d wrong",bad);}
 {int bad=0;static char*g[]={"/proc/self/exe","code","5",0};extern char**environ;for(int i=0;i<200;i++){volatile int x=0;pid_t p=vfork();if(!p){x=1;execve(g[0],g,environ);_exit(1);}if(!x)bad++;int s=reap(p);bad+=!WIFEXITED(s)||WEXITSTATUS(s)!=5;}CHECK(!bad,"vfork shares memory and the parent waits: %d",bad);}
 DONE();}
