// Arguments at and beyond the end of the guest's addresses: refused as on Linux, and the program lives. Each case in a child.
// The addresses above 0x7000... are where our own code lies in the guest's process, and nothing natively.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <sched.h>
#include <stdio.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>
static unsigned long bad[]={1ul<<63,0xffff800000000000,0x800000000000,0x7ffffffff000,0x700000000000,0x700000010000,0x6ffffffffffc};
static char b[64];
static int is(long r,int e){return r==-1&&errno==e;}
static int file(void){return open("/tmp/edges",O_RDONLY);}
// The first four only: a base may lie anywhere below.
static int base(int i){return i>3||is(syscall(SYS_arch_prctl,0x1002,bad[i]),EPERM)&&is(syscall(SYS_arch_prctl,0x1001,bad[i]),EPERM);}
static int child(int i){return i>3||is(syscall(SYS_clone,SIGCHLD|CLONE_SETTLS,0,0,0,bad[i]),EPERM);}
static int rd(int i){int f=file();return read(f,b,2)==2&&is(syscall(SYS_read,f,bad[i],8),EFAULT)&&read(f,b,8)==8&&b[0]=='c'&&b[7]=='j';}
static int prd(int i){int f=file();return is(syscall(SYS_pread64,f,bad[i],8,0),EFAULT)&&read(f,b,8)==8&&b[0]=='a';}
static int st(int i){int f=file();return is(syscall(SYS_fstat,f,bad[i]),EFAULT)&&read(f,b,8)==8;}
static int dir(int i){int f=open("/proc/self",O_RDONLY|O_DIRECTORY);close(f);f=open("/tmp",O_RDONLY|O_DIRECTORY);return is(syscall(SYS_getdents64,f,bad[i],4096),EFAULT);}
static int far(int i){int f=file();return read(f,b,2)==2&&is(lseek(f,LONG_MAX-i%2,SEEK_CUR),EINVAL)&&lseek(f,0,SEEK_CUR)==2&&is(lseek(f,LONG_MIN+i,SEEK_CUR),EINVAL);}
int main(void){
  struct{char*n;int(*f)(int);}t[]={{"arch_prctl",base},{"clone with a base",child},{"read",rd},{"pread",prd},{"fstat",st},{"getdents64",dir},{"lseek",far}};
  int f=open("/tmp/edges",O_CREAT|O_WRONLY|O_TRUNC,0644),wrong=0,n=sizeof bad/sizeof*bad;write(f,"abcdefghijklmnop",16);close(f);
  for(int i=0;i<sizeof t/sizeof*t;i++)for(int k=0;k<n;k++){int s,c=fork();if(!c)_exit(t[i].f(k)?0:1);waitpid(c,&s,0);
    if(s){wrong++;printf("WRONG %s, %#lx: %s\n",t[i].n,bad[k],WIFSIGNALED(s)?"the program was killed":"another answer than Linux's");}}
  printf("%s edges: %d of %d calls answered as by Linux\n",wrong?"WRONG":"ok",(int)(sizeof t/sizeof*t)*n-wrong,(int)(sizeof t/sizeof*t)*n);return !!wrong;}
