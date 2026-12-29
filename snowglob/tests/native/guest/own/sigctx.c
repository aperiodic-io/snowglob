// what a handler sees and may change: fault address, kind of access, codes, registers, floating point state, mask
#include "own.h"
#include <immintrin.h>
static volatile int sig,code,err,trap;static volatile unsigned long addr,cr2,rip,oldm;static volatile unsigned mx;static volatile unsigned short cw;static volatile int fix;static ucontext_t*volatile up;
static void h(int s,siginfo_t*i,void*c){ucontext_t*u=c;unsigned m;unsigned short f;asm volatile("stmxcsr %0\n fnstcw %1":"=m"(m),"=m"(f));mx=m;cw=f;sig=s;code=i->si_code;addr=(unsigned long)i->si_addr;greg_t*g=u->uc_mcontext.gregs;err=g[REG_ERR];trap=g[REG_TRAPNO];cr2=g[REG_CR2];rip=g[REG_RIP];oldm=g[REG_OLDMASK];
 g[REG_RIP]+=fix;if(fix<0)g[REG_RIP]=g[REG_R15];g[REG_EFL]&=~0x40100;}
#define TRY(ins,...) do{sig=0;fix=-1;asm volatile("lea 1f(%%rip),%%r15\n" ins "\n1:"::__VA_ARGS__:"r15","rax","rcx","rdx","memory","cc","xmm0","xmm1");}while(0)
int main(){static char st[65536];stack_t ss={.ss_sp=st,.ss_size=sizeof st};sigaltstack(&ss,0);for(int s=1;s<32;s++)if(s==SIGSEGV||s==SIGBUS||s==SIGILL||s==SIGFPE||s==SIGTRAP)on(s,h,SA_ONSTACK|SA_NODEFER);
 char*ro=mmap(0,4096,PROT_READ,MAP_PRIVATE|MAP_ANONYMOUS,-1,0),*no=mmap(0,4096,PROT_NONE,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);
 TRY("movb $1,(%0)","r"(ro+5));CHECK(sig==SIGSEGV&&code==SEGV_ACCERR&&addr==(unsigned long)ro+5,"write to read-only: code %d",code);CHECK((err&2)&&trap==14,"err %d trap %d: the handler can tell that it was a write",err,trap);CHECK(cr2==(unsigned long)ro+5);
 TRY("movb (%0),%%al","r"(no));CHECK(sig==SIGSEGV&&code==SEGV_ACCERR&&!(err&2)&&trap==14,"read: code %d err %d trap %d",code,err,trap);
 TRY("movb (%0),%%al","r"(8l));CHECK(sig==SIGSEGV&&code==SEGV_MAPERR&&addr==8);CHECK(err==4,"err %d",err);
 TRY("jmp *%0","r"(ro));CHECK(sig==SIGSEGV&&code==SEGV_ACCERR&&(err&16),"execute: err %d",err);asm volatile("");
 TRY("movb (%0),%%al","r"(0x8000000000000000ul));CHECK(sig==SIGSEGV&&code==SI_KERNEL&&addr==0,"no address: code %d addr %lx",code,addr);CHECK(trap==13,"trap %d",trap);
 TRY("hlt","r"(0));CHECK(sig==SIGSEGV&&code==SI_KERNEL,"hlt: sig %d code %d",sig,code);
 TRY("ud2","r"(0));CHECK(sig==SIGILL&&code==ILL_ILLOPN,"ud2: sig %d code %d",sig,code);CHECK(addr==rip);CHECK(trap==6,"trap %d",trap);
 {extern char L[];sig=0;fix=0;asm volatile("int3\n.globl L\nL:");CHECK(sig==SIGTRAP&&code==SI_KERNEL,"int3: sig %d code %x",sig,code);CHECK(rip==(unsigned long)L,"rip %lx, wanted %lx",rip,(unsigned long)L);}
 {sig=0;fix=0;asm volatile("sub $128,%%rsp\n pushf\n orl $0x100,(%%rsp)\n popf\n nop\n nop\n add $128,%%rsp":::"cc","memory");CHECK(sig==SIGTRAP&&code==TRAP_TRACE,"single step: sig %d code %d",sig,code);}
 TRY("xor %%edx,%%edx\n mov $1,%%eax\n divl %0","r"(0));CHECK(sig==SIGFPE&&code==FPE_INTDIV,"division: code %d",code);CHECK(trap==0);
 {unsigned m=0x1f80&~0x200,d=0x1f80;float z=0;TRY("ldmxcsr %0\n movss %1,%%xmm1\n mov $0x3f800000,%%eax\n movd %%eax,%%xmm0\n divss %%xmm1,%%xmm0","m"(m),"m"(z));CHECK(sig==SIGFPE&&code==FPE_FLTDIV,"SSE division: sig %d code %d",sig,code);CHECK(mx==0x1f80,"mxcsr in the handler %x",mx);asm volatile("ldmxcsr %0"::"m"(d));}
 {unsigned short c=0x037b,b;TRY("fninit\n fldcw %0\n fld1\n fldz\n fdivrp\n fwait","m"(c));CHECK(sig==SIGFPE&&code==FPE_FLTDIV,"x87 division: sig %d code %d",sig,code);CHECK(cw==0x37f,"control word in the handler %x",cw);asm volatile("fninit");}
 {unsigned m=0x9fc0,d;asm volatile("ldmxcsr %0"::"m"(m));fix=0;sig=0;on(SIGUSR1,h,0);raise(SIGUSR1);asm volatile("stmxcsr %0":"=m"(d));CHECK(mx==0x1f80,"a handler starts with the default mxcsr, not that of the interrupted code: %x",mx);CHECK(d==0x9fc0,"and the old one returns: %x",d);m=0x1f80;asm volatile("ldmxcsr %0"::"m"(m));}
 {sig=0;fix=-1;asm volatile("lea 1f(%%rip),%%r15\n pushf\n orl $0x40000,(%%rsp)\n popf\n movl 1(%0),%%eax\n1: pushf\n andl $~0x40000,(%%rsp)\n popf"::"r"(anon(4096)):"r15","rax","cc","memory");CHECK(sig==SIGBUS&&code==BUS_ADRALN,"alignment check: sig %d code %d",sig,code);}
 TRY("int $0x80","r"(0));CHECK(1,"int 0x80: sig %d",sig);
 TRY("cli","r"(0));CHECK(sig==SIGSEGV&&code==SI_KERNEL,"cli");
 TRY("inb $0x80,%%al","r"(0));CHECK(sig==SIGSEGV&&code==SI_KERNEL,"in");
 {char*g=anon(4096);munmap(g,4096);int f=open("e",O_RDWR|O_CREAT,0600);char*m=mmap(0,4096,3,MAP_SHARED,f,0);TRY("movb (%0),%%al","r"(m));CHECK(sig==SIGBUS&&code==BUS_ADRERR&&addr==(unsigned long)m&&trap==14,"behind the end of a file: sig %d code %d trap %d",sig,code,trap);}
 DONE();}
