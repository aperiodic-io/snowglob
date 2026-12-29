// stop, continue and kill of a process whose threads run on several CPUs: nothing runs any more when waitpid tells
#include "own.h"
static volatile long*c;static void*w(void*a){for(;;)c[8*(long)a]++;}
static pid_t kid(void){pid_t p=fork();if(!p){for(long i=1;i<4;i++)go(w,(void*)i);w(0);}while(!c[0]||!c[8]||!c[16]||!c[24])sched_yield();return p;}
int main(){c=shm_(4096);int ran=0,sl=0,lost=0;long v[4];
 pid_t p=kid();for(int k=0;k<200;k++){int s;kill(p,SIGSTOP);waitpid(p,&s,WUNTRACED);if(!WIFSTOPPED(s))lost++;for(int i=0;i<4;i++)v[i]=c[8*i];for(volatile int i=0;i<100000;i++);for(int i=0;i<4;i++)if(v[i]!=c[8*i])ran++;
  kill(p,SIGCONT);waitpid(p,&s,WCONTINUED);if(!WIFCONTINUED(s))lost++;double e=now()+1;while(now()<e&&(v[0]==c[0]||v[1]==c[8]||v[2]==c[16]||v[3]==c[24]))sched_yield();if(now()>=e)sl++;}
 CHECK(!ran,"%d threads went on after the stop was reported",ran);CHECK(!sl,"%d times a thread did not go on",sl);CHECK(!lost);kill(p,SIGKILL);reap(p);
 ran=0;for(int k=0;k<200;k++){memset((void*)c,0,4096);p=kid();kill(p,SIGKILL);int s=reap(p);if(!WIFSIGNALED(s))lost++;for(int i=0;i<4;i++)v[i]=c[8*i];for(volatile int i=0;i<100000;i++);for(int i=0;i<4;i++)if(v[i]!=c[8*i])ran++;}
 CHECK(!ran,"%d threads wrote after their process was reported dead",ran);CHECK(!lost);DONE();}
