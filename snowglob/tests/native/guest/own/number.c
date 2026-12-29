// timeout: 20
// System call numbers that no table has are refused, whatever stands in the 64 bits: Linux looks at the lower 32 only.
// Otherwise a program can make a call past its own filter, since the number goes into a sum that wraps (with overflow checks: ends its kernel).
#include "own.h"
#include <linux/filter.h>
#include <linux/seccomp.h>
#include <stddef.h>
#include <sys/prctl.h>
static long raw(unsigned long n,long a){long r;asm volatile("syscall":"=a"(r):"a"(n),"D"(a),"S"(0),"d"(0):"rcx","r11","memory");return r;}
static void noted(int s){(void)s;}
static void all(long uid){
  static const unsigned long base[]={0,-1,-2,-4096,1UL<<63,1UL<<32,0x7fffffff00000000,0x40000000,0x80000000,10000,2000,0x7fffffffffffffff};
  static const long add[]={0,39,102,335,500,511,512,2033,2213,-10000+172,-2000+37};
  for(unsigned i=0;i<sizeof base/8;i++)for(unsigned j=0;j<sizeof add/8;j++){
    unsigned long n=base[i]+add[j];unsigned low=n;if(low<470&&low!=39&&low!=102)continue;
    long r=raw(n,-1),want=low==39?getpid():low==102?uid:-ENOSYS;CHECK(r==want,"%lx: %ld, not %ld",n,r,want);}
}
int main(){
  all(getuid());
  // While signals begin calls again.
  signal(SIGALRM,noted);ualarm(200,200);for(int i=0;i<30000;i++)raw(-1L-i%3,0);ualarm(0,0);
  // A filter sees the number that is carried out: getuid is refused under all of its names.
  struct sock_filter f[]={BPF_STMT(BPF_LD|BPF_W|BPF_ABS,offsetof(struct seccomp_data,nr)),BPF_JUMP(BPF_JMP|BPF_JEQ|BPF_K,102,0,1),
    BPF_STMT(BPF_RET|BPF_K,SECCOMP_RET_ERRNO|EPERM),BPF_STMT(BPF_RET|BPF_K,SECCOMP_RET_ALLOW)};
  struct sock_fprog p={4,f};SYS(prctl(PR_SET_NO_NEW_PRIVS,1,0,0,0));SYS(prctl(PR_SET_SECCOMP,2,&p));
  all(-EPERM);
  DONE();
}
