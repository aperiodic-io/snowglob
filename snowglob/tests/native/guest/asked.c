// A filter that forbids a call counts for files opened before it, too. For ten calls on descriptors: a file or folder is opened; then the filter comes, from this thread, from another one for all (TSYNC), or in a child that shares the memory.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <linux/filter.h>
#include <linux/seccomp.h>
#include <sched.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/prctl.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <pthread.h>
#include <unistd.h>
static const struct{const char*n;int nr,dir;}C[]={{"read",__NR_read,0},{"pread64",__NR_pread64,0},{"lseek",__NR_lseek,0},{"fstat",__NR_fstat,0},{"newfstatat",__NR_newfstatat,0},{"fcntl: copy",__NR_fcntl,0},{"fcntl: flags",__NR_fcntl,0},{"dup",__NR_dup,0},{"close",__NR_close,0},{"getdents64",__NR_getdents64,1}};
static volatile int set,go;static int what;
static long call(int i,int f){static char b[8192];struct stat s;switch(i){
  case 0:return syscall(SYS_read,f,b,8);case 1:return syscall(SYS_pread64,f,b,8,0);case 2:return syscall(SYS_lseek,f,0,SEEK_CUR);case 3:return syscall(SYS_fstat,f,&s);
  case 4:return syscall(SYS_newfstatat,f,"",&s,AT_EMPTY_PATH);case 5:return syscall(SYS_fcntl,f,F_DUPFD_CLOEXEC,0);case 6:return syscall(SYS_fcntl,f,F_GETFL);case 7:return syscall(SYS_dup,f);
  case 8:return syscall(SYS_close,f);default:return syscall(SYS_getdents64,f,b,sizeof b);}}
static void filter(int i,int flags){struct sock_filter p[]={{BPF_LD|BPF_W|BPF_ABS,0,0,0},{BPF_JMP|BPF_JEQ|BPF_K,0,1,C[i].nr},{BPF_RET|BPF_K,0,0,SECCOMP_RET_ERRNO|EXDEV},{BPF_RET|BPF_K,0,0,SECCOMP_RET_ALLOW}};struct sock_fprog g={4,p};
  if(prctl(PR_SET_NO_NEW_PRIVS,1,0,0,0)||syscall(__NR_seccomp,SECCOMP_SET_MODE_FILTER,flags,&g))_exit(9);}
static void*other(void*a){while(!go);filter(what,SECCOMP_FILTER_FLAG_TSYNC);set=1;for(;;)pause();}
static int late(int i,int f){int n=0;for(int k=0;k<5;k++){errno=0;n+=!(call(i,f)==-1&&errno==EXDEV);}return n;}
static int file;static int shares(void*a){filter(what,0);_exit(!!late(what,file));}
int main(int c,char**v){
  int n=c>1?atoi(v[1]):60,bad=0;char big[4096]={1};int f=open("/tmp/g2",O_CREAT|O_WRONLY|O_TRUNC,0644);write(f,big,sizeof big);close(f);
  for(int i=0;i<10;i++)for(int mode=0;mode<3;mode++){int wrong=0,odd=0;
    for(int k=0;k<n;k++){int p=fork(),st;if(!p){what=i;pthread_t t;if(mode==1)pthread_create(&t,0,other,0);
        // Used before: whatever that made faster ends with the filter.
        for(int r=0;r<3;r++){int x=open(C[i].dir?"/usr":"/tmp/g2",O_RDONLY|(C[i].dir?O_DIRECTORY:0));if(i!=8)call(i,x);else{struct stat s;fstat(x,&s);}close(x);}
        file=open(C[i].dir?"/usr":"/tmp/g2",O_RDONLY|(C[i].dir?O_DIRECTORY:0));if(i!=8&&k&1)call(i,file);
        if(mode==0)filter(i,0);
        if(mode==1){go=1;while(!set);}
        if(mode==2){char*s=mmap(0,65536,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);int q=clone(shares,s+65536,CLONE_VM|SIGCHLD,0);waitpid(q,&st,0);_exit(st?WIFEXITED(st)?WEXITSTATUS(st):8:0);}
        _exit(!!late(i,file));}
      waitpid(p,&st,0);if(st){if(WIFEXITED(st)&&WEXITSTATUS(st)==1)wrong++;else odd++;}}
    if(wrong||odd){printf("%s, filter %s: %d of %d went through, %d ended otherwise\n",C[i].n,(char*[]){"of its own","from another thread","in a child that shares the memory"}[mode],wrong,n,odd);bad+=wrong+odd;}}
  printf("%s asked: 10 calls, 3 ways to get a filter, %d processes each, %d calls answered although forbidden\n",bad?"WRONG":"ok",n,bad);return!!bad;}
