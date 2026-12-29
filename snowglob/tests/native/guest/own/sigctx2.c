// a handler changes the saved registers, xmm registers and mask; nesting; siglongjmp; alternate stack flags
#include "own.h"
#include <setjmp.h>
static void h(int s,siginfo_t*i,void*c){ucontext_t*u=c;u->uc_mcontext.gregs[REG_RBX]=0xabcdef;u->uc_mcontext.fpregs->_xmm[3].element[0]=0x40490fdb;sigaddset(&u->uc_sigmask,SIGUSR2);}
static volatile int in,depth,max;static void n(int s,siginfo_t*i,void*c){if(++depth>max)max=depth;if(depth<20)raise(s);depth--;}
static sigjmp_buf jb;static void j(int s,siginfo_t*i,void*c){siglongjmp(jb,1);}
static volatile int onstk;static void a(int s,siginfo_t*i,void*c){stack_t o;sigaltstack(0,&o);onstk=o.ss_flags;stack_t x={.ss_flags=SS_DISABLE};errno=0;if(sigaltstack(&x,0)==0)onstk|=0x100;}
static volatile siginfo_t si;static void sih(int s,siginfo_t*i,void*c){si=*i;}
int main(){on(SIGUSR1,h,0);unsigned long b=1;unsigned x=0;pid_t p=getpid();
 asm volatile("xor %%ebx,%%ebx\n pxor %%xmm3,%%xmm3\n syscall\n mov %%rbx,%0\n movd %%xmm3,%1":"=r"(b),"=r"(x):"a"(SYS_kill),"D"(p),"S"(SIGUSR1):"rbx","rcx","r11","xmm3","memory");CHECK(b==0xabcdef,"rbx %lx",b);CHECK(x==0x40490fdb,"xmm3 %x",x);
 sigset_t m;sigprocmask(0,0,&m);CHECK(sigismember(&m,SIGUSR2),"the changed mask stays after the handler");sigemptyset(&m);sigprocmask(SIG_SETMASK,&m,0);
 on(SIGUSR1,n,SA_NODEFER);raise(SIGUSR1);CHECK(max==20);
 on(SIGSEGV,j,0);int k=0;while(k<1000){if(sigsetjmp(jb,1)){k++;continue;}*(volatile int*)8=1;}CHECK(k==1000);
 static char st[65536];stack_t ss={.ss_sp=st,.ss_size=sizeof st};sigaltstack(&ss,0);on(SIGUSR1,a,SA_ONSTACK);raise(SIGUSR1);CHECK(onstk==SS_ONSTACK,"flags in handler %x",onstk);
 ss.ss_flags=SS_AUTODISARM;int r=sigaltstack(&ss,0);if(!r){onstk=0;raise(SIGUSR1);CHECK(onstk==(SS_DISABLE|0x100),"SS_AUTODISARM accepted: it is off inside the handler: %x",onstk);sigaltstack(0,&ss);CHECK(ss.ss_flags&SS_AUTODISARM,"flags after %x",ss.ss_flags);}
 on(SIGCHLD,sih,0);pid_t q=fork();if(!q)_exit(7);int s=reap(q);CHECK(si.si_code==CLD_EXITED&&si.si_status==7&&si.si_pid==q);
 on(SIGUSR2,sih,0);pthread_kill(pthread_self(),SIGUSR2);CHECK(si.si_code==SI_TKILL&&si.si_pid==p);kill(p,SIGUSR2);CHECK(si.si_code==SI_USER&&si.si_pid==p);union sigval v={.sival_ptr=(void*)0x123456789abcul};sigqueue(p,SIGUSR2,v);CHECK(si.si_code==SI_QUEUE&&si.si_value.sival_ptr==v.sival_ptr);
 {int f[2];pipe(f);close(f[0]);on(SIGPIPE,sih,0);CHECK(write(f[1],"x",1)==-1&&errno==EPIPE&&si.si_signo==SIGPIPE);}
 on(SIGUSR1,sih,SA_RESETHAND);raise(SIGUSR1);struct sigaction o;sigaction(SIGUSR1,0,&o);CHECK(o.sa_handler==SIG_DFL);DONE();}
