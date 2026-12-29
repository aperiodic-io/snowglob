// Every call that takes or gives the number of a process, thread, group or user, from inside new user and process namespaces.
// Prints lines that must be the same on Linux and here. usage, as root: nsnum [DEPTH]
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <linux/futex.h>
#include <pthread.h>
#include <sched.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/prctl.h>
#include <sys/ptrace.h>
#include <sys/uio.h>
#include <sys/resource.h>
#include <sys/socket.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#include <grp.h>
#define R(what,x) do{errno=0;long r_=(x);printf("%s: %ld %s\n",what,r_,r_<0?strerrorname(errno):"");fflush(stdout);}while(0)
static const char*strerrorname(int e){static char b[16];switch(e){case EPERM:return"EPERM";case ESRCH:return"ESRCH";case EINVAL:return"EINVAL";case EACCES:return"EACCES";case ECHILD:return"ECHILD";case EAGAIN:return"EAGAIN";case ENOENT:return"ENOENT";case ENOMEM:return"ENOMEM";case EDEADLK:return"EDEADLK";case EROFS:return"EROFS";case EBADF:return"EBADF";}sprintf(b,"errno %d",e);return b;}
static void put(const char*f,const char*t){int d=open(f,O_WRONLY);if(d<0||write(d,t,strlen(t))<0)printf("cannot write %s: %s\n",f,strerrorname(errno));close(d);}
static void lines(const char*f,const char**want){char b[8192];int d=open(f,O_RDONLY);long n=d<0?-1:read(d,b,sizeof b-1);if(n<0){printf("%s: %s\n",f,strerrorname(errno));return;}close(d);b[n]=0;
  for(char*l=strtok(b,"\n");l;l=strtok(0,"\n"))for(const char**w=want;*w;w++)if(!strncmp(l,*w,strlen(*w)))printf("%s %s\n",f,l);}
static int outside,out_fd;static volatile int tid2,go,lock;
static void on(int s,siginfo_t*i,void*u){(void)u;char b[99];int n=sprintf(b,"signal %d code %d from pid %d uid %d value %d\n",s,i->si_code,i->si_pid,i->si_uid,i->si_code==SI_QUEUE?i->si_value.sival_int:0);if(write(1,b,n)){}}
static void nap(int ms){struct timespec t={ms/1000,ms%1000*1000000L};while(nanosleep(&t,&t)&&errno==EINTR);}
static long fu(int op){return syscall(SYS_futex,&lock,op,0,0,0,0);}
static void*second(void*a){(void)a;prctl(PR_SET_NAME,"second");tid2=syscall(SYS_gettid);while(!go)nap(1);
  long r=fu(FUTEX_LOCK_PI);printf("second has the lock: %ld, the word names it: %d, died %d\n",r,(lock&FUTEX_TID_MASK)==tid2,!!(lock&FUTEX_OWNER_DIED));fu(FUTEX_UNLOCK_PI);
  while(go<2)nap(1);return 0;}
static void*dies(void*a){(void)a;fu(FUTEX_LOCK_PI);go=1;nap(150);return 0;}
static char*signame(int st){static char b[60];if(WIFSTOPPED(st))sprintf(b,"stopped by %d, event %d",WSTOPSIG(st),st>>16);else sprintf(b,"ended %d",st);return b;}
// A traced child, its child, and every number that one of them or the tracer sees. from_outside: the child is process 1 of new namespaces.
static void traced(int from_outside){
  int st,t=fork();if(!t){struct sigaction sa={.sa_sigaction=on,.sa_flags=SA_SIGINFO};sigaction(SIGUSR1,&sa,0);ptrace(PTRACE_TRACEME,0,0,0);raise(SIGSTOP);
    if(from_outside){unshare(CLONE_NEWUSER|CLONE_NEWPID|CLONE_NEWNS);put("/proc/self/setgroups","deny");put("/proc/self/uid_map","0 1000 1");put("/proc/self/gid_map","0 1000 1");}
    int k=fork();if(!k){if(from_outside&&syscall(SYS_mount,"proc","/proc","proc",0,0))puts("mount");raise(SIGUSR1);const char*w[]={"Pid:","TracerPid:",0};lines("/proc/self/status",w);_exit(4);}
    int s;waitpid(k,&s,0);_exit(3);}
  siginfo_t i;memset(&i,0,sizeof i);R("waitid traced",waitid(P_PID,t,&i,WSTOPPED));printf("its own number %d, uid %d code %d status %d\n",i.si_pid==t,i.si_uid,i.si_code,i.si_status);
  R("options",ptrace(PTRACE_SETOPTIONS,t,0,PTRACE_O_TRACEFORK|PTRACE_O_TRACEEXIT));R("continue",ptrace(PTRACE_CONT,t,0,0));int w=waitpid(t,&st,0);printf("%d %s\n",w==t,signame(st));
  memset(&i,0,sizeof i);R("siginfo of the event",ptrace(PTRACE_GETSIGINFO,t,0,&i));printf("from itself: %d uid %d code %d\n",from_outside?1:i.si_pid==t,i.si_uid,i.si_code);unsigned long m=0;R("message",ptrace(PTRACE_GETEVENTMSG,t,0,&m));int k=m;R("what it names",waitpid(k,&st,__WALL)==k?0:-1);printf("%s\n",signame(st));ptrace(PTRACE_CONT,t,0,0);char n[60];sprintf(n,"/proc/%d/status",k);const char*pp[]={"PPid:",0};if(!from_outside)lines(n,pp);
  R("siginfo",ptrace(PTRACE_GETSIGINFO,k,0,&i));printf("from itself: %d uid %d code %d\n",i.si_pid==(from_outside?1:k),i.si_uid,i.si_code);
  R("continue",ptrace(PTRACE_CONT,k,0,0));waitpid(k,&st,__WALL);printf("%s\n",signame(st));R("siginfo",ptrace(PTRACE_GETSIGINFO,k,0,&i));printf("from itself: %d uid %d code %d\n",i.si_pid==(from_outside?1:k),i.si_uid,i.si_code);
  // Told only when it stopped again: it prints as well, and whose line came first would be chance.
  long go=ptrace(PTRACE_CONT,k,0,SIGUSR1);waitpid(k,&st,__WALL);R("continue with that signal",go);printf("%s\n",signame(st));R("message",ptrace(PTRACE_GETEVENTMSG,k,0,&m)?-1:m);R("continue",ptrace(PTRACE_CONT,k,0,0));
  memset(&i,0,sizeof i);R("waitid of its end",waitid(P_PID,k,&i,WEXITED|__WALL));printf("its number %d, uid %d code %d status %d\n",i.si_pid==k,i.si_uid,i.si_code,i.si_status);
  while(waitpid(t,&st,0)==t&&WIFSTOPPED(st)){printf("%s\n",signame(st));ptrace(PTRACE_CONT,t,0,st>>16?0:SIGUSR1);}printf("%s\n",signame(st));fflush(stdout);}
static void inside(int depth){
  printf("== depth %d\n",depth);fflush(stdout);
  struct sigaction sa={.sa_sigaction=on,.sa_flags=SA_SIGINFO|SA_RESTART};sigaction(SIGUSR1,&sa,0);sigaction(SIGRTMIN,&sa,0);
  int c=fork();if(!c){sigaction(SIGUSR1,&sa,0);for(;;)pause();}
  int z=fork();if(!z)_exit(7);nap(50);
  R("me",getpid());R("child",c);R("group",getpgrp());R("parent",getppid());
  cpu_set_t s;CPU_ZERO(&s);CPU_SET(0,&s);struct sched_param p={0},p1={1};
  int who[]={0,c,z,outside,-1};const char*name[]={"self","child","zombie","outsider","-1"};
  for(int i=0;i<5;i++){int w=who[i];printf("-- %s\n",name[i]);fflush(stdout);
    cpu_set_t g;R("getaffinity",syscall(SYS_sched_getaffinity,w,sizeof g,&g)>0?0:-1);
    if(w!=z)R("setaffinity",syscall(SYS_sched_setaffinity,w,sizeof s,&s));
    R("getscheduler",sched_getscheduler(w));R("getparam",sched_getparam(w,&p));
    if(w!=z){R("setscheduler batch",sched_setscheduler(w,SCHED_BATCH,&p));R("getscheduler",sched_getscheduler(w));}
    if(w!=z)R("setparam 1",sched_setparam(w,&p1));
    if(i<4){R("getpriority",getpriority(PRIO_PROCESS,w));if(w!=z){R("setpriority 1",setpriority(PRIO_PROCESS,w,1));R("getpriority",getpriority(PRIO_PROCESS,w));}}
    if(i){clockid_t k=((~(clockid_t)w)<<3)|2;struct timespec t;if(w!=z)R("clock of process",clock_gettime(k,&t));R("clock of thread",clock_gettime(k|4,&t));}
    if(w>0){int f=syscall(SYS_pidfd_open,w,0);R("pidfd_open",f<0?-1:0);if(w!=z)R("pidfd signal 0",syscall(SYS_pidfd_send_signal,f,0,0,0));
      R("kill 0",kill(w,0));R("getpgid",getpgid(w));R("getsid",getsid(w));if(f>=0)close(f);}
  }
  puts("-- groups and users");fflush(stdout);
  R("nice of the group",getpriority(PRIO_PGRP,0));R("nice of the group by number",getpriority(PRIO_PGRP,getpgrp()));R("group of the outsider",getpriority(PRIO_PGRP,outside));
  R("setpriority of user 0",setpriority(PRIO_USER,0,5));R("child now",getpriority(PRIO_PROCESS,c));R("a user without a map",getpriority(PRIO_USER,4242));
  R("setpriority of user 4242",setpriority(PRIO_USER,4242,9));
  R("lower again",setpriority(PRIO_PROCESS,0,0));
  puts("-- signals");fflush(stdout);
  siginfo_t q;memset(&q,0,sizeof q);q.si_signo=SIGUSR1;q.si_code=SI_QUEUE;q.si_pid=getpid();q.si_uid=getuid();q.si_value.sival_int=42;
  R("rt_sigqueueinfo child",syscall(SYS_rt_sigqueueinfo,c,SIGUSR1,&q));nap(50);
  R("rt_sigqueueinfo self",syscall(SYS_rt_sigqueueinfo,getpid(),SIGUSR1,&q));R("rt_sigqueueinfo outsider",syscall(SYS_rt_sigqueueinfo,outside,SIGUSR1,&q));
  int f=syscall(SYS_pidfd_open,c,0);R("pidfd with siginfo",syscall(SYS_pidfd_send_signal,f,SIGUSR1,&q,0));nap(50);R("pidfd without",syscall(SYS_pidfd_send_signal,f,SIGUSR1,0,0));nap(50);
  q.si_code=0;R("pidfd, siginfo as from kill",syscall(SYS_pidfd_send_signal,f,SIGUSR1,&q,0));
  q.si_code=SI_QUEUE;R("inherited pidfd of the outsider",syscall(SYS_pidfd_send_signal,out_fd,SIGUSR1,0,0));R("the same with siginfo",syscall(SYS_pidfd_send_signal,out_fd,SIGUSR1,&q,0));
  puts("-- a second thread");fflush(stdout);
  pthread_t t,d;pthread_create(&t,0,second,0);while(!tid2)nap(1);
  R("its number",tid2);R("rt_sigqueueinfo to its number",syscall(SYS_rt_sigqueueinfo,tid2,SIGUSR1,&q));
  R("tgkill",syscall(SYS_tgkill,getpid(),tid2,SIGUSR1));nap(20);
  R("its affinity",syscall(SYS_sched_setaffinity,tid2,sizeof s,&s));
  struct timespec ts;R("its clock",clock_gettime(((~(clockid_t)tid2)<<3)|6,&ts));
  struct sigevent ev={.sigev_notify=SIGEV_THREAD_ID,.sigev_signo=SIGRTMIN};ev._sigev_un._tid=tid2;timer_t tm;
  R("timer for it",syscall(SYS_timer_create,((~(clockid_t)tid2)<<3)|6,&ev,&tm));ev._sigev_un._tid=outside;R("timer for the outsider",syscall(SYS_timer_create,CLOCK_MONOTONIC,&ev,&tm));
  char n[99];const char*w[]={"Name:","Tgid:","Pid:","PPid:","NStgid:","NSpid:","Uid:","Gid:",0},*all[]={"",0};
  sprintf(n,"/proc/%d/task/%d/status",getpid(),tid2);lines(n,w);sprintf(n,"/proc/%d/task/%d/comm",getpid(),tid2);lines(n,all);
  int cf=open(n,O_RDWR);R("comm of it",cf<0?-1:write(cf,"renamed",7));char l[99];sprintf(n,"/proc/self/fd/%d",cf);long k=readlink(n,l,98);l[k<0?0:k]=0;printf("%s is %s\n","that descriptor",l);close(cf);
  sprintf(n,"/proc/%d/task/%d/stat",getpid(),tid2);{char b[999];int x=open(n,O_RDONLY);k=read(x,b,998);b[k<0?0:k]=0;close(x);int a=0,pp=0,g=0,se=0;char st,*e=strrchr(b,')');a=atoi(b);if(e)sscanf(e+1," %c %d %d %d",&st,&pp,&g,&se);printf("stat: %d %d %d %d\n",a,pp,g,se);}
  sprintf(n,"/proc/%d/status",c);lines(n,w);sprintf(n,"/proc/%d/status",outside);lines(n,w);
  puts("-- locks with priority inheritance");fflush(stdout);
  lock=0;R("lock",fu(FUTEX_LOCK_PI));printf("the word names me: %d\n",(lock&FUTEX_TID_MASK)==syscall(SYS_gettid));R("lock again",fu(FUTEX_LOCK_PI));
  go=1;while(!(lock&FUTEX_WAITERS))nap(1);nap(20);R("unlock with one waiting",fu(FUTEX_UNLOCK_PI));nap(50);
  lock=tid2;R("try one of another",fu(FUTEX_TRYLOCK_PI));R("unlock one of another",fu(FUTEX_UNLOCK_PI));lock=outside;R("one of the outsider",fu(FUTEX_LOCK_PI));
  lock=0;go=0;pthread_create(&d,0,dies,0);while(!go)nap(1);{long r=fu(FUTEX_LOCK_PI);printf("the holder ended: %ld, names me %d, died %d\n",r,(lock&FUTEX_TID_MASK)==syscall(SYS_gettid),!!(lock&FUTEX_OWNER_DIED));}
  go=2;pthread_join(t,0);pthread_join(d,0);
  puts("-- tracing");fflush(stdout);
  R("attach to the outsider",ptrace(PTRACE_ATTACH,outside,0,0));R("seize it",ptrace(PTRACE_SEIZE,outside,0,0));{long a=0;struct iovec l={&a,8},r={&outside,8};R("read the outsider",syscall(SYS_process_vm_readv,outside,&l,1,&r,1,0));R("read the child",syscall(SYS_process_vm_readv,c,&l,1,&r,1,0));}
  traced(0);
  R("oom_score_adj lower",({int x=open("/proc/self/oom_score_adj",O_WRONLY);int r=write(x,"-5",2);close(x);r;}));R("oom_score_adj higher",({int x=open("/proc/self/oom_score_adj",O_WRONLY);int r=write(x,"5",1);close(x);r;}));
  struct rlimit r8={65536,65536};R("limit of locked memory",setrlimit(RLIMIT_MEMLOCK,&r8));void*m=mmap(0,1<<20,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);R("mlock above it",mlock(m,1<<20));R("mlock below it",mlock(m,32768));
  r8.rlim_max=r8.rlim_cur=1<<20;R("raise the limit",setrlimit(RLIMIT_MEMLOCK,&r8));
  struct rlimit rn={1,1};R("limit of processes",setrlimit(RLIMIT_NPROC,&rn));int x=fork();if(!x)_exit(0);R("fork above it",x<0?-1:0);
  R("O_NOATIME, a file of the real root",({int o=open("/etc/passwd",O_RDONLY|O_NOATIME);if(o>=0)close(o),o=0;o;}));
  R("SCHED_FIFO",sched_setscheduler(0,SCHED_FIFO,&p1));
  puts("-- waiting");fflush(stdout);
  siginfo_t i;memset(&i,0,sizeof i);R("waitid zombie",waitid(P_PID,z,&i,WEXITED));printf("pid %d uid %d status %d\n",i.si_pid,i.si_uid,i.si_status);R("waitid outsider",waitid(P_PID,outside,&i,WEXITED));R("wait4 outsider",waitpid(outside,0,WNOHANG));
  R("waitid by pidfd, nobody ended",waitid(P_PIDFD,f,&i,WEXITED|WNOHANG));R("pidfd kill",syscall(SYS_pidfd_send_signal,f,SIGKILL,0,0));memset(&i,0,sizeof i);R("waitid by pidfd",waitid(P_PIDFD,f,&i,WEXITED));printf("pid %d uid %d status %d\n",i.si_pid,i.si_uid,i.si_status);
  R("signal to who is gone",syscall(SYS_pidfd_send_signal,f,SIGUSR1,0,0));R("the same with siginfo",syscall(SYS_pidfd_send_signal,f,SIGUSR1,&q,0));
}
static int peer;
static void deeper(int depth,int most,int uid){
  if(unshare(CLONE_NEWUSER|CLONE_NEWPID|CLONE_NEWNS)){printf("unshare: %s\n",strerrorname(errno));exit(1);}
  char b[64];put("/proc/self/setgroups","deny");sprintf(b,"0 %d 1",uid);put("/proc/self/uid_map",b);put("/proc/self/gid_map",b);
  int c=fork();if(c){int s;waitpid(c,&s,0);exit(WEXITSTATUS(s));}
  if(syscall(SYS_mount,"proc","/proc","proc",0,0))printf("mount: %s\n",strerrorname(errno));
  if(depth<most){for(int i=0;i<9;i++){int x=fork();if(!x)_exit(0);waitpid(x,0,0);}int x=fork();if(!x)deeper(depth+1,most,0);int s;waitpid(x,&s,0);exit(WEXITSTATUS(s));}
  setpgid(0,0);inside(depth);
  struct ucred u;socklen_t l=sizeof u;getsockopt(peer,SOL_SOCKET,SO_PEERCRED,&u,&l);printf("SO_PEERCRED of a pair from outside: %d %d %d\n",u.pid,u.uid,u.gid);
  int v[2];socketpair(AF_UNIX,SOCK_STREAM,0,v);l=sizeof u;getsockopt(v[0],SOL_SOCKET,SO_PEERCRED,&u,&l);printf("of an own pair: %d %d %d\n",u.pid,u.uid,u.gid);
  fflush(stdout);exit(0);}
int main(int c,char**v){
  setvbuf(stdout,0,_IOLBF,0);int most=c>1?atoi(v[1]):1;
  for(int i=0;i<400;i++){int x=fork();if(!x)_exit(0);waitpid(x,0,0);} // so that no number inside is one outside
  int s[2];socketpair(AF_UNIX,SOCK_STREAM,0,s);peer=s[0];
  outside=fork();if(!outside){if(setresgid(1000,1000,1000)|setresuid(1000,1000,1000))_exit(1);struct sigaction sa={.sa_sigaction=on,.sa_flags=SA_SIGINFO};sigaction(SIGUSR1,&sa,0);for(;;)pause();}
  out_fd=syscall(SYS_pidfd_open,outside,0);nap(50);
  int x=fork();if(!x){setgroups(0,0);if(setresgid(1000,1000,1000)|setresuid(1000,1000,1000))exit(1);prctl(PR_SET_DUMPABLE,1);deeper(1,most,1000);}
  int st;waitpid(x,&st,0);printf("== outside again: status %d\n",st);
  R("nice of the outsider",getpriority(PRIO_PROCESS,outside));R("its scheduler",sched_getscheduler(outside));cpu_set_t g;sched_getaffinity(outside,sizeof g,&g);cpu_set_t me;sched_getaffinity(0,sizeof me,&me);printf("its CPUs are untouched: %d\n",!memcmp(&g,&me,sizeof g));
  puts("-- traced from outside");x=fork();if(!x){setgroups(0,0);if(setresgid(1000,1000,1000)|setresuid(1000,1000,1000))exit(1);prctl(PR_SET_DUMPABLE,1);traced(1);exit(0);}waitpid(x,0,0);
  puts("-- rights across user namespaces, the same process numbers");fflush(stdout);
  x=fork();if(!x){setgroups(0,0);if(setresgid(1000,1000,1000)|setresuid(1000,1000,1000))exit(1);prctl(PR_SET_DUMPABLE,1);int g[2],bk[2];pipe(g);pipe(bk);char z=0;
    int q=fork();if(!q){if(unshare(CLONE_NEWUSER))puts("unshare");put("/proc/self/setgroups","deny");put("/proc/self/uid_map","0 1000 1");put("/proc/self/gid_map","0 1000 1");
      long a=0;struct iovec l={&a,8},r={&outside,8};R("a root inside: attach to its own user's process outside",ptrace(PTRACE_ATTACH,outside,0,0));R("seize",ptrace(PTRACE_SEIZE,outside,0,0));R("read its memory",syscall(SYS_process_vm_readv,outside,&l,1,&r,1,0));R("seize its parent",ptrace(PTRACE_SEIZE,getppid(),0,0));
      write(g[1],&z,1);for(;;)pause();}
    read(g[0],&z,1);long a=0;struct iovec l={&a,8},r={&outside,8};R("who made the namespace: read memory inside",syscall(SYS_process_vm_readv,q,&l,1,&r,1,0));R("seize",ptrace(PTRACE_SEIZE,q,0,0));kill(q,SIGKILL);waitpid(q,0,0);
    q=fork();if(!q){if(unshare(CLONE_NEWUSER))puts("unshare");R("a root inside asks its parent outside to trace it",ptrace(PTRACE_TRACEME,0,0,0));_exit(0);}waitpid(q,0,0);
    q=fork();if(!q){if(unshare(CLONE_NEWUSER))puts("unshare");write(g[1],&z,1);for(;;)pause();}read(g[0],&z,1);
    int o=fork();if(!o){if(unshare(CLONE_NEWUSER))puts("unshare");R("a root inside: seize the root of a sister",ptrace(PTRACE_SEIZE,q,0,0));_exit(0);}waitpid(o,0,0);kill(q,SIGKILL);exit(0);}
  waitpid(x,0,0);
  R("it lives",waitpid(outside,0,WNOHANG));kill(outside,SIGKILL);waitpid(outside,0,0);return 0;}
