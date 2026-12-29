// Ported from tests/native/guest/own/clonefail.c, so that it runs here against Linux without Docker (K6 of the first outside review:
// a failed CLONE_PIDFD left the child running).
// Every way in which clone can fail, as the first call in a new pid namespace: no child runs, no descriptor stays behind, and the
// namespace gets no process 1 later.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>
static _Atomic int bad_;
// What passed is said without its numbers (pids, errnos), so that Linux and ours print the same.
#define CHECK(c,...) do{int ok_=!!(c);if(!ok_)bad_++;char b_[700];int n_=snprintf(b_,300,"%-3s %s",ok_?"ok":"NO",#c);if(!ok_)n_+=snprintf(b_+n_,300,"  " __VA_ARGS__);b_[n_++]='\n';if(write(1,b_,n_)<0){}}while(0)
#define DONE() do{fflush(stdout);_exit(bad_?1:0);}while(0)
#define SYS(x) ({long r_=(long)(x);if(r_==-1){printf("NO  setup: %s: %s\n",#x,strerror(errno));fflush(stdout);_exit(3);}r_;})
#include <sched.h>
#include <sys/mman.h>
#include <sys/resource.h>
#include <sys/syscall.h>
#ifndef CLONE_PIDFD
#define CLONE_PIDFD 0x1000
#endif
static int say[2];
static long child(unsigned long flags,void*p,void*c){long k=syscall(SYS_clone,flags|SIGCHLD,0,p,c,0);if(!k){char b=getpid();write(say[1],&b,1);_exit(getpid());}return k;}
// How many descriptors there are, and whether a child that should not be has said something.
static int fds(void){int n=0;for(int i=0;i<200;i++)n+=fcntl(i,F_GETFD)>=0;return n;}
static int heard(void){char b;usleep(20000);fcntl(say[0],F_SETFL,O_NONBLOCK);int n=0;while(read(say[0],&b,1)==1)n++;return n;}
static void way(const char*name,unsigned long flags,void*p,void*c,int few,int want){
  int st,k=fork();if(k){waitpid(k,&st,0);CHECK(st==0,"%s: %x",name,st);return;}
  bad_=0;SYS(unshare(CLONE_NEWUSER|CLONE_NEWPID));struct rlimit l,old;getrlimit(RLIMIT_NOFILE,&old);l=old;
  heard();int before=fds();if(few){l.rlim_cur=before;setrlimit(RLIMIT_NOFILE,&l);}
  k=child(flags,p,c);int e=errno;setrlimit(RLIMIT_NOFILE,&old);
  if(want){CHECK(k==-1&&e==want,"%s: %d %d",name,k,e);CHECK(heard()==0,"%s",name);CHECK(fds()==before,"%s: %d %d",name,fds(),before);
    CHECK(waitpid(-1,&st,WNOHANG)==-1&&errno==ECHILD,"%s",name);
    // Linux closes the namespace for good when its first process does not come to be.
    k=child(0,0,0);CHECK(k==-1&&errno==ENOMEM,"%s, the next: %d %d",name,k,errno);
  }else{CHECK(k>0&&waitpid(k,&st,0)==k&&st==1<<8,"%s: %d %d %x",name,k,e,st);k=child(0,0,0);CHECK(k==-1&&errno==ENOMEM,"%s, after process 1: %d %d",name,k,errno);}
  DONE();
}
// At the limit of processes nothing has begun yet: once there is room, the first child is process 1.
static void limit(void){
  int st,k=fork();if(k){waitpid(k,&st,0);CHECK(st==0,"limit of processes: %x",st);return;}
  bad_=0;struct rlimit old,l;SYS(setgid(54321));SYS(setuid(54321));SYS(unshare(CLONE_NEWUSER|CLONE_NEWPID));
  getrlimit(RLIMIT_NPROC,&old);l=old;l.rlim_cur=1;SYS(setrlimit(RLIMIT_NPROC,&l));heard();
  k=child(0,0,0);CHECK(k==-1&&errno==EAGAIN,"limit of processes: %d %d",k,errno);CHECK(heard()==0,"limit of processes");
  SYS(setrlimit(RLIMIT_NPROC,&old));k=child(0,0,0);CHECK(k>0&&waitpid(k,&st,0)==k&&st==1<<8,"limit of processes, the next: %d %x",k,st);
  DONE();
}
int main(){
  setbuf(stdout,0);SYS(pipe(say));static int ok;void*bad=(void*)8;
  way("nothing wrong",0,0,0,0,0);
  way("ptid",CLONE_PARENT_SETTID,bad,0,0,0);
  way("ctid",CLONE_CHILD_SETTID|CLONE_CHILD_CLEARTID,0,bad,0,0);
  way("pidfd",CLONE_PIDFD,&ok,0,0,0);
  way("pidfd, address",CLONE_PIDFD,bad,0,0,EFAULT);
  way("pidfd, no descriptor left",CLONE_PIDFD,&ok,0,1,EMFILE);
  limit();
  DONE();
}
