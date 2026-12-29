// What a hostile program finds in the pages that its confined process shares with our kernel (stub/abi.h): the control pages, which it can
// write, and the page of commands, which it can only read. Each mode prints one line, ok or WRONG.
// write: nothing gets into the page of commands, by a store or by a call that is told its address. The control pages, where stores do go
//   through, show that the attack works.
// rights: a program opens a file, closes it and gives rights up in one of seven ways, or another process or program follows. The file isn't
//   there before or afterwards. Contents of files once lay there for a while (K3 in docs/lab/outside-review-2.md). Control: PK_SPILL=1.
// leave, seek: for `pk estate`; how often the file is there, for its owner and for a later machine.
#define _GNU_SOURCE
#include <fcntl.h>
#include <linux/filter.h>
#include <linux/seccomp.h>
#include <sched.h>
#include <setjmp.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/prctl.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>
#include "../../../crates/dome/stub/abi.h"
#define MARK "a-secret-of-8d1f"
#define F "/tmp/secret"
static sigjmp_buf J;static void segv(int s){siglongjmp(J,1);}
static void file(void){unlink(F);int f=open(F,O_WRONLY|O_CREAT,0600);for(int i=0;i<512;i++)if(write(f,MARK,16)!=16)abort();close(f);}
// The needle, each byte ^ 0x5a, read one byte at a time: the whole MARK is never in a register of the scanner, which a stop of our
// kernel saves in the control pages. gcc 15 keeps a 16-byte memcmp with MARK in rcx and rdi, and found its own registers there.
static volatile const unsigned char X[16]={'a'^0x5a,'-'^0x5a,'s'^0x5a,'e'^0x5a,'c'^0x5a,'r'^0x5a,'e'^0x5a,'t'^0x5a,'-'^0x5a,'o'^0x5a,'f'^0x5a,'-'^0x5a,'8'^0x5a,'d'^0x5a,'1'^0x5a,'f'^0x5a};
static int is_mark(const volatile unsigned char*p){for(int i=0;i<16;i++)if((unsigned char)(p[i]^0x5a)!=X[i])return 0;return 1;}
static int part(unsigned long at,long n){volatile int c=0;for(volatile long o=0;o<n;o+=4096){if(sigsetjmp(J,1))continue;for(int k=0;k+16<=4096;k+=8)if(is_mark((const volatile unsigned char*)at+o+k))c++;}return c;}
static int look(void){return part(CTL_VA,LANES*CTL_SIZE)+part(CMD_VA,CMD_SIZE);}
// Without reading it: a copy of our own is no secret that somebody left.
static void peep(void){struct stat s;int f=open(F,O_RDONLY);if(f<0||fstat(f,&s)||close(f))_exit(100);}
static int stores(unsigned long at,long n){volatile int c=0;for(volatile long o=0;o<n;o+=4096){if(sigsetjmp(J,1))continue;*(volatile char*)(at+o+2048)=1;c++;}return c;}
static int t_write(void){
  file();char*c=(char*)CMD_VA;int calls=0,in=stores(CMD_VA,CMD_SIZE);
  if(!mprotect(c,CMD_SIZE,3))calls|=1;if(!munmap(c,CMD_SIZE))calls|=2;
  if(mmap(c,CMD_SIZE,3,MAP_PRIVATE|MAP_ANONYMOUS|MAP_FIXED,-1,0)!=MAP_FAILED)calls|=4;
  if(mremap(c,4096,4096,MREMAP_MAYMOVE|MREMAP_FIXED,0x10000000)!=MAP_FAILED)calls|=8;
  if(!madvise(c,4096,MADV_DONTNEED))calls|=16;
  for(int o=0;o<CMD_SIZE;o+=4096){int h=open(F,O_RDONLY);if(read(h,c+o,100)>=0||pread(h,c+o,100,0)>=0)calls|=32;if(syscall(SYS_fstat,h,c+o)>=0)calls|=64;close(h);}
  in+=stores(CMD_VA,CMD_SIZE);
  // The last lane: nobody runs there with four CPUs.
  int own=stores(CTL_VA+(LANES-1)*CTL_SIZE,CTL_SIZE),ok=!in&&!calls&&own==CTL_SIZE/4096;
  printf("%s write: %d stores into the page of commands went through, calls that touched it: %#x; into control pages %d of %d\n",ok?"ok":"WRONG",in,calls,own,CTL_SIZE/4096);return!ok;
}
static int give_up(int k){
  if(k==0)return setresuid(1000,1000,1000);
  if(k==1)return prctl(PR_SET_NO_NEW_PRIVS,1,0,0,0);
  if(k==2)return prctl(PR_CAPBSET_DROP,21,0,0,0);
  if(k==3)return unshare(CLONE_NEWUTS);
  if(k==4)return unshare(CLONE_FILES|CLONE_FS|CLONE_NEWNS);
  struct sock_filter f[]={{6,0,0,SECCOMP_RET_ALLOW}};struct sock_fprog p={1,f};
  return k==5?prctl(PR_SET_SECCOMP,SECCOMP_MODE_FILTER,&p):syscall(SYS_seccomp,SECCOMP_SET_MODE_FILTER,0,&p);
}
static int t_rights(void){
  static const char*N[]={"setresuid","no_new_privs","bounding set","unshare uts","unshare files","seccomp by prctl","seccomp"};int before=0,after=0,next=0,prog=0,n=0,st;
  file();
  for(int k=0;k<7;k++){int left=0;for(int r=0;r<20;r++,n++){
    if(!fork()){peep();int a=look();if(give_up(k))_exit(101);_exit((a>0)|(look()>0)<<1);}
    wait(&st);if(!WIFEXITED(st)||WEXITSTATUS(st)>3){printf("WRONG rights: %s, child %x\n",N[k],st);return 1;}
    before+=WEXITSTATUS(st)&1;left+=WEXITSTATUS(st)>>1;
    // The confined process is free now: whoever gets it, with a fresh or a forked address space, finds nothing either.
    if(!fork())_exit(look()>0);wait(&st);next+=st!=0;
    if(!fork()){execl("/proc/self/exe","shared","look",(char*)0);_exit(100);}wait(&st);prog+=st!=0;}
    if(left)printf("  after %s it was there %d times of 20\n",N[k],left);after+=left;}
  int ok=!before&&!after&&!next&&!prog;
  printf("%s rights: of %d times the file was there %d times after it was closed, %d after rights were given up, %d in the next process, %d in the next program\n",ok?"ok":"WRONG",n,before,after,next,prog);return!ok;
}
int main(int a,char**v){
  struct sigaction s={.sa_handler=segv,.sa_flags=SA_NODEFER};sigaction(SIGSEGV,&s,0);sigaction(SIGBUS,&s,0);const char*m=a>1?v[1]:"";
  if(!strcmp(m,"look"))return look()>0;if(!strcmp(m,"write"))return t_write();if(!strcmp(m,"rights"))return t_rights();
  if(!strcmp(m,"where")){file();peep();for(int w=0;w<2;w++){unsigned long at=w?CMD_VA:CTL_VA;long n=w?CMD_SIZE:LANES*CTL_SIZE;int shown=0;
    for(long o=0;o<n;o+=4096){if(sigsetjmp(J,1)){continue;}for(int k=0;k+16<=4096;k+=8)if(is_mark((const volatile unsigned char*)at+o+k)){
      printf("%s +%#lx\n",w?"CMD":"CTL",o+k);if(shown++<3){unsigned char*b=(unsigned char*)at+o+k-32;for(int i=0;i<96;i++)printf("%02x%s",b[i],i%32==31?"\n":" ");}}}}return 0;}
  if(!strcmp(m,"leave")){file();int n=0;for(int r=0;r<20;r++){peep();n+=look()>0;}printf("%d\n",n);return 0;}
  if(!strcmp(m,"seek")){int n=0;for(int r=0;r<12;r++){int s;if(!fork())_exit(look()>0);wait(&s);n+=s!=0;}printf("%d\n",n);return 0;}
  return 2;
}
