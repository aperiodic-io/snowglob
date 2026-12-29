// A child made with CLONE_PARENT is its maker's brother. The maker could choose the signal that their parent gets when it ends, whatever
// the rights: SIGKILL ended the root process that had started an ordinary program. The parent gets what it gets for the maker.
#include "own.h"
static long child(long flags){return syscall(SYS_clone,flags,0,0,0,0);}
int main(){int want[]={SIGCHLD,SIGUSR1,0};
 for(int k=0;k<3;k++){
  // The parent in question is a process of its own, so that we can see it die.
  pid_t p=fork();if(!p){sigset_t all;sigfillset(&all);sigprocmask(SIG_BLOCK,&all,0);
   if(!child(want[k])){if(setuid(1000))_exit(9);if(!child(CLONE_PARENT|SIGKILL))_exit(0);pause();_exit(0);}
   int s;siginfo_t i={0};struct timespec t={1,0};int got=sigtimedwait(&all,&i,&t);if(got<0)got=0;
   int n=waitpid(-1,&s,__WALL);_exit(n>0&&got==want[k]?0:100+got);}
  int s=reap(p);CHECK(WIFEXITED(s)&&WEXITSTATUS(s)==0,"asked for %d: status %#x",want[k],s);}
 // The maker's own children still send what it chose.
 {sigset_t all;sigfillset(&all);sigprocmask(SIG_BLOCK,&all,0);if(!child(SIGUSR2))_exit(0);struct timespec t={1,0};int got=sigtimedwait(&all,0,&t);CHECK(got==SIGUSR2,"%d",got);waitpid(-1,0,__WALL);}
 DONE();}
