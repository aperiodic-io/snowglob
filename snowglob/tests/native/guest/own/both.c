// what a call waits for and a signal arrive together: the result wins, as Linux looks for it before it looks for signals
#include "own.h"
static volatile int n;static void h(int s){n++;}
static void set(int s,int f){struct sigaction a={.sa_handler=h,.sa_flags=f};sigaction(s,&a,0);}
static int P[2],Q[2];
int main(){int st,r;set(SIGCHLD,0);
 {int bad=0;for(int i=0;i<200;i++){n=0;int c=fork();if(!c){usleep(i%4*300);_exit(3);}r=wait(&st);bad+=r!=c;if(r!=c)while(wait(&st)<0&&errno==EINTR);}CHECK(!bad,"wait with a handler for SIGCHLD: %d of 200 not the child",bad);}
 {int bad=0;for(int i=0;i<200;i++){int c=fork();if(!c){usleep(i%4*300);_exit(3);}siginfo_t si;r=waitid(P_PID,c,&si,WEXITED);bad+=r!=0;if(r)while(waitpid(c,&st,0)<0&&errno==EINTR);}CHECK(!bad,"waitid: %d of 200",bad);}
 set(SIGCHLD,SA_NOCLDWAIT);{int bad=0;for(int i=0;i<200;i++){int c=fork();if(!c){usleep(i%4*300);_exit(3);}r=wait(&st);bad+=!(r==-1&&errno==ECHILD);if(r==-1&&errno==EINTR)while(wait(&st)>=0||errno==EINTR);}CHECK(!bad,"SA_NOCLDWAIT: wait ends with ECHILD: %d of 200 not",bad);}
 set(SIGCHLD,0);set(SIGUSR1,0);pipe(P);pipe(Q);int me=getpid(),c=fork();if(!c){char x;for(int i=0;i<300;i++){read(Q[0],&x,1);usleep(100);write(P[1],"x",1);kill(me,SIGUSR1);}_exit(0);}
 {int e=0;for(int i=0;i<300;i++){char x;n=0;write(Q[1],"g",1);while((r=read(P[0],&x,1))<0&&errno==EINTR)e++;while(!n)usleep(10);}CHECK(e==0,"a byte and then a signal: %d of 300 reads interrupted",e);}
 waitpid(c,&st,0);DONE();}
