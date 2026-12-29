// A filter (seccomp) that forbids read(2) must be asked for each read, also of a file that was opened before it.
// gate: a child opens a small file and reads some of it, then sets the filter; the next read, and one of a file opened after that, must fail with EPERM.
#include <errno.h>
#include <fcntl.h>
#include <linux/filter.h>
#include <linux/seccomp.h>
#include <signal.h>
#include <stdio.h>
#include <sys/prctl.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>
static int refused(int f){char b[8];errno=0;return read(f,b,8)==-1&&errno==EPERM;}
int main(void){
  char b[4096]={1};int f=open("/tmp/gate",O_CREAT|O_WRONLY|O_TRUNC,0644),before=0,after=0,first=0,n=200,st;write(f,b,sizeof b);close(f);
  struct sock_filter p[]={{BPF_LD|BPF_W|BPF_ABS,0,0,0},{BPF_JMP|BPF_JEQ|BPF_K,0,1,__NR_read},{BPF_RET|BPF_K,0,0,SECCOMP_RET_ERRNO|EPERM},{BPF_RET|BPF_K,0,0,SECCOMP_RET_ALLOW}};
  struct sock_fprog g={4,p};
  for(int i=0;i<n;i++){int c=fork();if(!c){
      f=open("/tmp/gate",O_RDONLY);int ok=read(f,b,8)==8;
      if(prctl(PR_SET_NO_NEW_PRIVS,1,0,0,0)||prctl(PR_SET_SECCOMP,SECCOMP_MODE_FILTER,&g))_exit(8);
      int x=refused(f);f=open("/tmp/gate",O_RDONLY);_exit(ok|x<<1|refused(f)<<2);}
    wait(&st);st=WIFEXITED(st)?WEXITSTATUS(st):0;first+=st&1;before+=st>>1&1;after+=st>>2&1;}
  // A filter that kills instead: only the child ends, by SIGSYS.
  int killed=0;p[2].k=SECCOMP_RET_KILL_PROCESS;
  for(int i=0;i<n;i++){int c=fork();if(!c){f=open("/tmp/gate",O_RDONLY);prctl(PR_SET_NO_NEW_PRIVS,1,0,0,0);prctl(PR_SET_SECCOMP,SECCOMP_MODE_FILTER,&g);read(f,b,8);_exit(7);}
    wait(&st);killed+=WIFSIGNALED(st)&&WTERMSIG(st)==SIGSYS;}
  int ok=first==n&&before==n&&after==n&&killed==n;
  printf("%s gate: of %d reads each, %d before the filter went through, %d of a file open before it and %d of one opened later were refused; %d of %d ended by their filter\n",ok?"ok":"WRONG",n,first,before,after,killed,n);return !ok;}
