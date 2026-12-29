// A signal that ends the process comes while the thread that was woken for it ends, is ended by an exec, or blocks it. Another
// thread has it open, so the process must end all the same: also after SIGKILL one could live on.
#include "own.h"
static int kind;static volatile int run_;static char*self;
static void*other(void*x){if(kind==0){while(!run_)__builtin_ia32_pause();execl(self,self,"-y",(char*)0);}for(;;)pause();}
static int lost(int k,int sig,int times){int bad=0;kind=k;
 for(int i=0;i<times;i++){int pp[2];SYS(pipe(pp));int p=SYS(fork());
  if(!p){sigset_t s;sigemptyset(&s);sigaddset(&s,SIGTERM);go(other,0);if(write(pp[1],"x",1)!=1)_exit(9);for(volatile int j=0;j<40*(i%97);j++);
   run_=1;if(k==1)syscall(SYS_exit,0);if(k==2)syscall(SYS_rt_sigprocmask,SIG_BLOCK,&s,0,8);for(;;)pause();}
  char c;if(read(pp[0],&c,1)!=1)bad++;close(pp[0]);close(pp[1]);for(volatile int j=0;j<100*(i%89);j++);
  kill(p,sig);int st=0,w=0;double e=now()+3;while(!(w=waitpid(p,&st,WNOHANG))&&now()<e)usleep(100);
  if(!w){bad++;kill(p,SIGTERM);kill(p,SIGKILL);reap(p);}else if(!WIFSIGNALED(st)||WTERMSIG(st)!=sig)bad++;}
 return bad;}
int main(int n,char**a){if(n>1&&!strcmp(a[1],"-y"))for(;;)pause();self="/proc/self/exe";int t=n>1?atoi(a[1]):600,b;
 b=lost(0,SIGKILL,t);CHECK(!b,"%d of %d survive SIGKILL while another thread runs exec",b,t);
 b=lost(0,SIGTERM,t);CHECK(!b,"%d of %d survive SIGTERM while another thread runs exec",b,t);
 b=lost(1,SIGTERM,t);CHECK(!b,"%d of %d survive SIGTERM while the thread ends",b,t);
 b=lost(2,SIGTERM,t);CHECK(!b,"%d of %d survive SIGTERM while the thread blocks it",b,t);DONE();}
