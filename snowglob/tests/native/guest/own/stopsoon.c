// A stop is reported when the last thread stands, not when the first one has taken the signal: whoever waited for it may read
// the memory of the stopped process (a debugger, a supervisor that copies it) and has to find it at rest. ARG: rounds.
#include "own.h"
static volatile long*c;static void*w(void*a){volatile long*p=c+8*(long)a;for(;;)(*p)++;}
int main(int n,char**a){int rounds=n>1?atoi(a[1]):4000,ran=0,lost=0;c=shm_(4096);
 pid_t p=fork();if(!p){for(long i=1;i<4;i++)go(w,(void*)i);w(0);}
 for(int k=0;k<rounds;k++){long v[4];int s;for(int i=0;i<4;i++)v[i]=c[8*i];
  // On some rounds all four have to be at work at once, on others the stop comes while they still start.
  if(k%4)for(double e=now()+1;now()<e&&(v[0]==c[0]||v[1]==c[8]||v[2]==c[16]||v[3]==c[24]);)sched_yield();
  kill(p,SIGSTOP);waitpid(p,&s,WUNTRACED);for(int i=0;i<4;i++)v[i]=c[8*i];if(!WIFSTOPPED(s)||WSTOPSIG(s)!=SIGSTOP)lost++;
  for(volatile int i=0;i<20000;i++);for(int i=0;i<4;i++)if(v[i]!=c[8*i]){ran++;break;}
  kill(p,SIGCONT);waitpid(p,&s,WCONTINUED);if(!WIFCONTINUED(s))lost++;}
 CHECK(!ran,"%d of %d stops were reported while a thread went on",ran,rounds);CHECK(!lost,"%d answers were wrong",lost);
 // Continued or killed before all of them stand: nobody waits for ever, and nothing old is told later.
 for(int k=0;k<300;k++){int s;kill(p,SIGSTOP);kill(p,SIGCONT);while(waitpid(p,&s,WNOHANG|WUNTRACED|WCONTINUED)>0);long v=c[0]+c[8]+c[16]+c[24];
  double e=now()+5;while(now()<e&&v==c[0]+c[8]+c[16]+c[24])sched_yield();if(now()>=e)lost++;}
 CHECK(!lost,"%d times it did not go on",lost);
 kill(p,SIGSTOP);kill(p,SIGKILL);int s=reap(p);CHECK(WIFSIGNALED(s)&&WTERMSIG(s)==SIGKILL,"status %x",s);DONE();}
