// timeout: 60
// A fork that fails must leave no process 1 of a new pid namespace behind that isn't there. Its number came again, as a grandchild in
// that namespace; when its parent ended it was made its own parent, and at its own end the kernel looked for an heir for ever,
// holding the lock of all machines of the tenant.
#include "own.h"
#include <sched.h>
#include <sys/mman.h>
#include <sys/syscall.h>
static long fork_to(void*tid){return syscall(SYS_clone,CLONE_PARENT_SETTID|SIGCHLD,0,tid,0,0);}
static int real(void){char b[32]={0};return readlink("/proc/self",b,31)>0?atoi(b):-1;}
static long total(void){char b[200]={0};int f=open("/proc/meminfo",O_RDONLY);long n=0;if(read(f,b,199)>0)sscanf(b,"MemTotal: %ld",&n);close(f);return n<<10;}
// The number that a failed fork had comes again below the only process of the namespace.
static void again(void){
  int a=fork(),st;CHECK(a>=0,"%d",errno);if(a<0)return;
  if(!a){int lost=real()-1;for(int i=0;i<33000;i++){int p[2],r=0;if(pipe(p))_exit(9);int c=fork();
      if(!c){r=real();if(write(p[1],&r,4)<0)_exit(9);if(r==lost)usleep(300000);_exit(0);}
      close(p[1]);if(read(p[0],&r,4)<0)_exit(9);close(p[0]);if(r==lost)_exit(0);waitpid(c,0,0);}
    _exit(0);}
  SYS(waitpid(a,&st,0));CHECK(st==0,"%x",st);usleep(600000);
}
int main(int argc,char**argv){
  int st,k;setbuf(stdout,0);
  // Numbers below 300 don't come again.
  for(int i=0;i<300;i++){k=fork();if(!k)_exit(0);waitpid(k,0,0);}
  k=fork();if(!k){bad_=0;
    // Where the number should go is only a wish: Linux makes the child all the same, and it is process 1.
    SYS(unshare(CLONE_NEWUSER|CLONE_NEWPID));int c=fork_to((void*)8);if(!c)_exit(getpid());
    CHECK(c>0&&waitpid(c,&st,0)==c&&st==1<<8,"%d %x %d",c,st,errno);
    // It has ended, so the namespace is closed.
    if(c>0){int r=fork();if(!r)_exit(0);CHECK(r==-1&&errno==ENOMEM,"%d %d",r,errno);}
    else again();
    DONE();}
  waitpid(k,&st,0);CHECK(st==0,"%x",st);
  // "full", only in our machine: no fork while this process has more than half of the memory. Then there is room again.
  long n=total();if(argc>1){k=fork();if(!k){bad_=0;
    SYS(unshare(CLONE_NEWUSER|CLONE_NEWPID));n=n/10*6;char*m=mmap(0,n,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);CHECK(m!=MAP_FAILED);memset(m,1,n);
    int c=fork();if(!c)_exit(0);CHECK(c==-1&&errno==ENOMEM,"%d %d",c,errno);munmap(m,n);
    c=fork();if(!c)_exit(getpid());waitpid(c,&st,0);CHECK(c>0&&st==1<<8,"%d %x",c,st);
    DONE();}
    waitpid(k,&st,0);CHECK(st==0,"%x",st);}
  DONE();
}
