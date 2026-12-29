// timeout: 60
// exec from a second thread while the first one runs on another CPU: the thread that takes over its number is not taken for it and lost
#include "own.h"
static _Atomic int up;
static void*spin(void*x){up++;for(;;);}
static void*ex(void*x){char*g[]={"/proc/self/exe","after",0};up++;while(up<3);execv(g[0],g);_exit(99);}
int main(int n,char**v){
  // Gives up the CPU at once and again and again, so that it is queued while the old thread may not have noticed yet.
  if(n>1){for(int i=0;i<60;i++)sched_yield();_exit(7);}
  // Somebody else always wants the CPU.
  pid_t o[4];for(int i=0;i<4;i++)if(!(o[i]=fork())){prctl(PR_SET_PDEATHSIG,SIGKILL);for(;;);}
  int bad=0,late=0;for(int i=0;i<120&&late<3;i++){pid_t p=fork();if(!p){go(spin,0);go(ex,0);spin(0);}
    int s,k=0;while(waitpid(p,&s,WNOHANG)!=p){if(++k>3000){late++;kill(p,SIGKILL);waitpid(p,&s,0);break;}usleep(1000);}bad+=k<=3000&&(!WIFEXITED(s)||WEXITSTATUS(s)!=7);}
  for(int i=0;i<4;i++){kill(o[i],SIGKILL);waitpid(o[i],0,0);}
  CHECK(!late,"%d never ran again",late);CHECK(!bad,"%d ended otherwise",bad);DONE();}
