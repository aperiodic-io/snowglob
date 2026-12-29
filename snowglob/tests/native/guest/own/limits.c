// limits set with setrlimit do limit
#include "own.h"
#include <sys/sendfile.h>
static void lim(int r,long v){struct rlimit l={v,v};SYS(setrlimit(r,&l));}
static volatile sig_atomic_t g;static void h(int s){g=s;}
static int kid(void(*f)(void)){pid_t p=fork();if(!p){alarm(10);f();_exit(0);}return reap(p);}
#define E(x) if(!(x))_exit(__LINE__%250+1)
static void as(void){lim(RLIMIT_AS,64l<<20);E(mmap(0,1l<<20,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0)!=MAP_FAILED);E(mmap(0,100l<<20,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0)==MAP_FAILED&&errno==ENOMEM);E(mmap(0,100l<<20,0,MAP_PRIVATE|MAP_ANONYMOUS|MAP_NORESERVE,-1,0)==MAP_FAILED);long n=0;while(mmap(0,1l<<20,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0)!=MAP_FAILED)E(++n<70);E(n>30);E(sbrk(4<<20)==(void*)-1&&errno==ENOMEM);}
static void as2(void){void*p=mmap(0,8<<20,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);lim(RLIMIT_AS,40l<<20);E(mremap(p,8<<20,200<<20,MREMAP_MAYMOVE)==MAP_FAILED&&errno==ENOMEM);munmap(p,8<<20);E(mmap(0,8<<20,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0)!=MAP_FAILED);}
static void data(void){lim(RLIMIT_DATA,32l<<20);E(mmap(0,100l<<20,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0)==MAP_FAILED&&errno==ENOMEM);E(mmap(0,100l<<20,1,MAP_PRIVATE|MAP_ANONYMOUS,-1,0)!=MAP_FAILED);E(sbrk(64<<20)==(void*)-1);}
static void fsz(void){signal(SIGXFSZ,h);int f=open("big",O_CREAT|O_RDWR|O_TRUNC,0600);lim(RLIMIT_FSIZE,1000);char b[4096]={0};E(write(f,b,600)==600);E(write(f,b,600)==400);E(write(f,b,1)==-1&&errno==EFBIG&&g==SIGXFSZ);g=0;E(ftruncate(f,2000)==-1&&errno==EFBIG&&g==SIGXFSZ);E(ftruncate(f,1000)==0);}
// The limit holds for every way into a file, not only for write. What was moved counts first, the signal tells why no more was.
static void fmv(void){signal(SIGXFSZ,h);char b[8000]={0};int in=open("in",O_CREAT|O_RDWR|O_TRUNC,0600);E(write(in,b,8000)==8000);lim(RLIMIT_FSIZE,5000);
 #define NEW open("big",O_CREAT|O_RDWR|O_TRUNC,0600)
 #define NO(x) g=0;E((x)==-1&&errno==EFBIG&&g==SIGXFSZ)
 int f=NEW;off_t z=0;g=0;E(sendfile(f,in,&z,8000)==5000&&g==SIGXFSZ);z=0;NO(sendfile(f,in,&z,8000));E(z==0);
 loff_t from=0,to=0;f=NEW;g=0;E(syscall(SYS_copy_file_range,in,&from,f,&to,8000L,0)==5000&&g==0&&from==5000&&to==5000);NO(syscall(SYS_copy_file_range,in,&from,f,&to,100L,0));
 int p[2];E(pipe(p)==0&&write(p[1],b,100)==100);f=NEW;to=4950;g=0;E(splice(p[0],0,f,&to,100,0)==50&&g==SIGXFSZ);NO(splice(p[0],0,f,&to,50,0));E(read(p[0],b,100)==50);
 struct stat s;E(fstat(f,&s)==0&&s.st_size==5000);}
static void fsk(void){int f=open("big",O_CREAT|O_RDWR|O_TRUNC,0600);lim(RLIMIT_FSIZE,10);char b[40];write(f,b,40);write(f,b,40);}
static void nof(void){lim(RLIMIT_NOFILE,20);int f,n=0;while((f=dup(0))>=0)n++;E(errno==EMFILE&&n<=20&&n>5);E(dup2(0,25)==-1&&errno==EBADF);E(fcntl(0,F_DUPFD,25)==-1&&errno==EINVAL);int p[2];E(pipe(p)==-1&&errno==EMFILE);}
static void npr(void){SYS(setgid(4000));SYS(setuid(4000));lim(RLIMIT_NPROC,5);int n=0;pid_t k[20];while(n<20&&(k[n]=fork())>=0){if(!k[n]){pause();_exit(0);}n++;}int e=errno;for(int i=0;i<n;i++)kill(k[i],9);E(n==4&&e==EAGAIN);}
static int deep(int n){volatile char b[4096];b[0]=n;return n?deep(n-1)+b[0]:0;}
static void stk(void){lim(RLIMIT_STACK,256<<10);deep(100);}
static void stk2(void){deep(1000);}
static void stk0(void){lim(RLIMIT_STACK,256<<10);deep(20);}
static void lock_(void){SYS(setuid(4000));lim(RLIMIT_MEMLOCK,8192);void*p=mmap(0,1<<20,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);E(mlock(p,4096)==0);E(mlock(p,1<<20)==-1&&errno==ENOMEM);}
static void nice_(void){SYS(setuid(4000));lim(RLIMIT_NICE,0);E(setpriority(PRIO_PROCESS,0,-5)==-1&&errno==EACCES);E(setpriority(PRIO_PROCESS,0,5)==0);E(setpriority(PRIO_PROCESS,0,0)==-1);}
static void up(void){SYS(setuid(4000));lim(RLIMIT_NOFILE,20);struct rlimit l={30,30};E(setrlimit(RLIMIT_NOFILE,&l)==-1&&errno==EPERM);l=(struct rlimit){20,10};E(setrlimit(RLIMIT_NOFILE,&l)==-1&&errno==EINVAL);}
int main(){struct rlimit l={8<<20,RLIM_INFINITY};setrlimit(RLIMIT_STACK,&l);
#define T(f,...) {int s=kid(f);CHECK(__VA_ARGS__,#f": status %x (line %d)",s,WEXITSTATUS(s)-1);}
 T(as,s==0)T(as2,s==0)T(data,s==0)T(fsz,s==0)T(fmv,s==0)T(fsk,WIFSIGNALED(s)&&WTERMSIG(s)==SIGXFSZ)T(nof,s==0)T(npr,s==0)T(stk,WIFSIGNALED(s)&&WTERMSIG(s)==SIGSEGV)T(stk0,s==0)T(stk2,s==0)T(lock_,s==0)T(nice_,s==0)T(up,s==0)
 DONE();}
