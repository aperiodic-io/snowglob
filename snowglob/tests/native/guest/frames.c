// The guest's process has the descriptor of all memory of its tenant (3), open for writing. No call on it may reach the host: neither from
// the guest's own code nor from the `syscall` in ours that it may use to stop. (The filter asks where a call comes from only for the two
// calls that it lets through, so other places are no different; they are not tried, as what follows them hides the answer.) The guest itself has nothing open there, so our
// kernel answers EBADF. Any other answer comes from the host. The control is a worker whose filter lets write(2) through (stub.c).
#include <errno.h>
#include <signal.h>
#include <stdio.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>
static long at(unsigned long ip,long n,long a,long b,long c,long d,long e,long f){
  register long r10 asm("r10")=d,r8 asm("r8")=e,r9 asm("r9")=f;long r;
  asm volatile("sub $136,%%rsp\n call *%%rbx\n add $136,%%rsp":"=a"(r):"a"(n),"b"(ip),"D"(a),"S"(b),"d"(c),"r"(r10),"r"(r8),"r"(r9):"rcx","r11","r12","r13","r14","r15","memory");return r;}
static char b[4096]="a word for another machine";
asm("mine: syscall\n ret\n");extern char mine[];
int main(void){
  static struct{char*n;long nr,b,c,d,e;}t[]={{"write",SYS_write,(long)b,16},{"pwrite64",SYS_pwrite64,(long)b,16},{"pread64",SYS_pread64,(long)b,16},{"read",SYS_read,(long)b,16},
    {"writev",SYS_writev,(long)b,0},{"ftruncate",SYS_ftruncate,0},{"fallocate",SYS_fallocate,3,0,4096},{"sendfile",SYS_sendfile,3,0,16},{"dup",SYS_dup},{"fcntl",SYS_fcntl,0},{"close",SYS_close},{"fstat",SYS_fstat,(long)b},{"splice",SYS_splice,0,3,0,16}};
  unsigned long sites[64]={(unsigned long)mine};int n=1,wrong=0,asked=0,ended=0,st;
  for(int i=0;i<16;i++)close(3+i);
  for(unsigned char*p=(void*)0x700000001000;p<(unsigned char*)0x700000002fff&&n<64;p++)if(p[0]==0x0f&&p[1]==5&&p[2]==0xc3)sites[n++]=(unsigned long)p;
  for(int s=0;s<n;s++)for(int i=0;i<sizeof t/sizeof*t;i++){int p[2];pipe(p);fflush(0);
    // The child's pipe lies high, so that 3 is nothing of the guest's.
    int c=fork();if(!c){dup2(p[1],100);for(int k=3;k<20;k++)close(k);alarm(2);long r=at(sites[s],t[i].nr,3,t[i].b,t[i].c,t[i].d,t[i].e,0);
      syscall(SYS_write,100,&r,8);_exit(0);}
    close(p[1]);long r=0;int got=read(p[0],&r,8)==8;close(p[0]);waitpid(c,&st,0);asked++;
    if(!got)ended++;else if(r!=-EBADF){wrong++;printf("WRONG %s on the memory at %#lx: %ld\n",t[i].n,sites[s],r);}}
  int ok=!wrong&&n>1&&!ended;
  printf("%s frames: %d calls at %d places, %d refused by our kernel, %d ended the caller, %d reached the host\n",ok?"ok":"WRONG",asked,n,asked-ended-wrong,ended,wrong);return !ok;}
