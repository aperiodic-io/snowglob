// single wrong answers that public suites showed, each in a line or two
#include "own.h"
#include <dirent.h>
#include <arpa/inet.h>
#include <sys/xattr.h>
#include <sys/inotify.h>
static volatile int got;static _Atomic int cnt;static void h(int s,siginfo_t*i,void*c){got=s;cnt++;}
static int tcp(int*a,int*b){int l=socket(AF_INET,SOCK_STREAM,0);struct sockaddr_in s={.sin_family=AF_INET,.sin_addr.s_addr=htonl(0x7f000001)};socklen_t n=sizeof s;SYS(bind(l,(void*)&s,n));SYS(listen(l,5));getsockname(l,(void*)&s,&n);*a=socket(AF_INET,SOCK_STREAM,0);SYS(connect(*a,(void*)&s,n));*b=SYS(accept(l,0,0));close(l);return 0;}
static int put(const char*p,const char*v){int f=open(p,O_WRONLY);if(f<0)return -errno;int r=write(f,v,strlen(v));r=r<0?-errno:r;close(f);return r;}
static const char*get(const char*p){static char b[8192];int f=open(p,O_RDONLY),n=f<0?0:read(f,b,sizeof b-1);b[n<0?0:n]=0;close(f);return b;}
static void*idle(void*a){pause();return 0;}static _Atomic int tid;static void*named(void*a){prctl(PR_SET_NAME,"other");tid=gettid();for(;;)pause();}
int main(){on(SIGPIPE,h,0);
 {for(int i=0;i<40;i++)dup(0);DIR*d=opendir("/proc/self/fd");struct dirent*e;while((e=readdir(d))){int f=atoi(e->d_name);if(f>2&&f!=dirfd(d))close(f);}closedir(d);int left=0;for(int i=3;i<200;i++)left+=fcntl(i,F_GETFD)>=0;CHECK(!left,"%d descriptors survive closing everything in /proc/self/fd",left);
  // the same with a small buffer, as musl programs do
  for(int i=0;i<40;i++)dup(0);int f=open("/proc/self/fd",O_RDONLY|O_DIRECTORY);char b[256];int n;while((n=syscall(SYS_getdents64,f,b,sizeof b))>0)for(int o=0;o<n;o+=*(unsigned short*)(b+o+16)){int x=atoi(b+o+19);if(x>2&&x!=f)close(x);}close(f);left=0;for(int i=3;i<200;i++)left+=fcntl(i,F_GETFD)>=0;CHECK(!left,"%d with a small buffer",left);}
 {int a,b;char c[8];tcp(&a,&b);SYS(write(b,"abc",3));close(b);ms(5);struct pollfd p={a,POLLIN|POLLOUT|POLLRDHUP,0};poll(&p,1,0);CHECK((p.revents&(POLLIN|POLLOUT|POLLRDHUP|POLLHUP|POLLERR))==(POLLIN|POLLOUT|POLLRDHUP),"half open connection: poll %x",p.revents);
  CHECK(write(a,"x",1)==1,"the first write after the peer has closed: errno %d",errno);ms(5);CHECK(!got);CHECK(read(a,c,8)==3,"what arrived before can be read");int r=read(a,c,8);CHECK(r==0,"then end of file: %d errno %d",r,errno);r=write(a,"x",1);CHECK(r==-1&&errno==EPIPE&&got==SIGPIPE,"the next write fails: %d %d",r,errno);close(a);}
 {int a,b;char c[8];tcp(&a,&b);SYS(write(a,"abc",3));ms(5);close(b);ms(5);int r=read(a,c,8);CHECK(r==-1&&errno==ECONNRESET,"closed with unread data: %d errno %d",r,errno);r=read(a,c,8);CHECK(r==0,"and end of file after that");close(a);}
 {int a,b;tcp(&a,&b);close(b);ms(5);char*big=calloc(1,256<<20);long r=write(a,big,256<<20);CHECK(r<256l<<20,"256 MB to a peer that has closed: %ld taken, errno %d",r,errno);close(a);free(big);}
 {int f=SYS(open("lk",O_RDWR|O_CREAT|O_TRUNC,0600));int p[2],q[2];pipe(p);pipe(q);pid_t k=fork();if(!k){struct flock l={.l_type=F_WRLCK,.l_start=20,.l_len=5};fcntl(f,F_SETLK,&l);l=(struct flock){.l_type=F_RDLCK,.l_start=1,.l_len=5};fcntl(f,F_SETLK,&l);l=(struct flock){.l_type=F_RDLCK,.l_start=6,.l_len=4};fcntl(f,F_SETLK,&l);write(p[1],"x",1);read(q[0],p,1);_exit(0);}char c;read(p[0],&c,1);
  struct flock l={.l_type=F_WRLCK};SYS(fcntl(f,F_GETLK,&l));CHECK(l.l_type==F_RDLCK&&l.l_start==1&&l.l_len==9&&l.l_pid==k,"F_GETLK gives the first lock, neighbours joined: type %d start %ld len %ld",l.l_type,(long)l.l_start,(long)l.l_len);write(q[1],"x",1);reap(k);}
 {on(SIGUSR1,h,0);cnt=0;pid_t me=getpid(),k=fork();if(!k){ms(30);kill(me,SIGUSR1);_exit(0);}sigset_t s;sigemptyset(&s);sigaddset(&s,SIGUSR1);siginfo_t i;struct timespec t={2,0};int r=sigtimedwait(&s,&i,&t);CHECK(r==SIGUSR1&&!cnt,"sigtimedwait for a signal that is not blocked: %d errno %d, handler ran %d times",r,errno,cnt);reap(k);}
 {on(SIGRTMIN,h,0);sigset_t s;sigemptyset(&s);sigaddset(&s,SIGRTMIN);sigaddset(&s,SIGUSR1);sigprocmask(SIG_BLOCK,&s,0);cnt=0;struct rlimit r={300,300};setrlimit(RLIMIT_SIGPENDING,&r);int ok=0,no=0;for(int i=0;i<5000;i++)if(sigqueue(getpid(),SIGRTMIN,(union sigval){i}))no+=errno==EAGAIN;else ok++;CHECK(ok+no==5000&&no>0,"%d queued, %d refused",ok,no);
  got=0;CHECK(kill(getpid(),SIGUSR1)==0);sigprocmask(SIG_UNBLOCK,&s,0);CHECK(cnt==ok+1,"%d of them and a plain signal came: %d",ok,cnt);}
 {pthread_t t=go(named,0);while(!tid)sched_yield();ms(10);cnt=0;siginfo_t i={0};i.si_code=SI_QUEUE;i.si_pid=getpid();int r=syscall(SYS_rt_sigqueueinfo,tid,SIGUSR1,&i);ms(20);CHECK(r==0&&cnt==1,"rt_sigqueueinfo to a thread id: %d, came %d times",r,cnt);
  char p[64];sprintf(p,"/proc/self/task/%d/comm",tid);CHECK(!strcmp(get(p),"other\n"),"name of another thread: %s",get(p));sprintf(p,"/proc/self/task/%d/stat",tid);const char*b=get(p);CHECK(atoi(b)==tid&&strstr(b,"(other) S "),"its stat: %.30s",b);sprintf(p,"/proc/self/task/%d/status",tid);CHECK(strstr(get(p),"Name:\tother\n")&&strstr(get(p),"State:\tS"),"its status");}
 {CHECK(put("/proc/self/comm","newname")==7&&!strncmp(get("/proc/self/comm"),"newname",7),"comm: %s",get("/proc/self/comm"));CHECK(put("/proc/self/oom_score_adj","500")==3&&atoi(get("/proc/self/oom_score_adj"))==500,"oom_score_adj: %s",get("/proc/self/oom_score_adj"));}
 {char*p=mmap(0,4096,3,MAP_PRIVATE|MAP_ANONYMOUS|MAP_32BIT,-1,0);CHECK(p==MAP_FAILED||(unsigned long)p<1ul<<31,"MAP_32BIT: %p",p);}
 {int f=epoll_create(0);CHECK(f==-1&&errno==EINVAL);}
 {int f=open("x",O_RDWR|O_CREAT,0600);char b[8];CHECK(fgetxattr(f,"user.a",b,8)==-1&&(errno==ENODATA||errno==ENOTSUP),"getxattr: errno %d",errno);CHECK(flistxattr(f,b,8)>=0,"listxattr: errno %d",errno);}
 {errno=0;CHECK(getpriority(PRIO_PROCESS,999999)==-1&&errno==ESRCH);errno=0;CHECK(getpriority(PRIO_PGRP,999999)==-1&&errno==ESRCH);}
 {pid_t k=fork();if(!k){struct rlimit r={0,0};setrlimit(RLIMIT_CORE,&r);abort();}int s=reap(k);CHECK(WIFSIGNALED(s)&&!WCOREDUMP(s),"no core file, none reported");}
 {int f=inotify_init1(IN_NONBLOCK);if(f>=0){int w=inotify_add_watch(f,".",IN_CREATE);char b[512];close(open("fresh",O_CREAT|O_RDWR,0600));CHECK(w<0||read(f,b,512)>0,"inotify accepted a watch and tells of a new file");}else CHECK(1);}
 {cpu_set_t s,o;sched_getaffinity(0,sizeof o,&o);if(CPU_COUNT(&o)>1){CPU_ZERO(&s);CPU_SET(1,&s);int r=sched_setaffinity(0,sizeof s,&s);int bad=0;if(!r)for(int i=0;i<200;i++){bad+=sched_getcpu()!=1;sched_yield();}cpu_set_t n;sched_getaffinity(0,sizeof n,&n);CHECK(r||(!bad&&CPU_COUNT(&n)==1),"bound to CPU 1: ran elsewhere %d of 200 times, %d CPUs reported",bad,CPU_COUNT(&n));sched_setaffinity(0,sizeof o,&o);}}
 {pid_t k=fork();if(!k)_exit(0);siginfo_t i;waitid(P_PID,k,&i,WEXITED|WNOWAIT);cpu_set_t s;int a=sched_getscheduler(k),b=sched_getaffinity(k,sizeof s,&s);errno=0;getpriority(PRIO_PROCESS,k);CHECK(a==0&&b==0&&!errno,"a child that ended and was not waited for: policy %d, CPUs %d, errno %d",a,b,errno);waitpid(k,0,0);}
 {struct sched_param p={0};int r=sched_setscheduler(0,SCHED_BATCH,&p);CHECK(r||sched_getscheduler(0)==SCHED_BATCH,"SCHED_BATCH: %d then %d",r,sched_getscheduler(0));}
 DONE();}
