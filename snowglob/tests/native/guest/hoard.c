// hoard KIND: makes ever more of one kind of thing in our kernel, until it is refused; then holds it. For `pk hoard`.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <grp.h>
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/eventfd.h>
#include <sys/file.h>
#include <sys/inotify.h>
#include <sys/mman.h>
#include <sys/msg.h>
#include <sys/resource.h>
#include <sys/sem.h>
#include <sys/shm.h>
#include <sys/socket.h>
#include <sys/timerfd.h>
#include <sys/wait.h>
#include <unistd.h>
#include <sys/stat.h>
static char big[1<<20];
static long*made; // of all processes together
static void one(void){__sync_fetch_and_add(made,1);}
static void end(const char*w){printf("refused: %s: %s, %ld made\n",w,strerror(errno),*made);fflush(stdout);for(;;)pause();}
#define TRY(x) do{errno=0;if((long)(x)<0)end(#x);one();}while(0)
// The same in as many processes as there may be.
static void crowd(void(*f)(int)){for(int i=0;;i++){int p=fork();if(!p){f(i);for(;;)pause();}if(p<0)end("fork");usleep(500);}}
static void vmas(int i){char*b=mmap(0,65000L*4096,PROT_NONE,MAP_PRIVATE|MAP_ANONYMOUS|MAP_NORESERVE,-1,0);if(b==MAP_FAILED)return;for(long k=0;k<32000;k++)if(mprotect(b+k*8192,4096,PROT_READ)<0)return;else one();}
static void pipes(int i){int p[2];for(;;){if(pipe2(p,O_NONBLOCK)<0)return;fcntl(p[1],F_SETPIPE_SZ,1<<20);while(write(p[1],big,65536)>0)one();}}
static void socks(int i){int p[2],n=8<<20;for(;;){if(socketpair(AF_UNIX,SOCK_STREAM|SOCK_NONBLOCK,0,p)<0)return;for(int k=0;k<2;k++){setsockopt(p[k],SOL_SOCKET,SO_SNDBUF,&n,4);while(write(p[k],big,65536)>0)one();}}}
static void dgrams(int i){int p[2];for(;;){if(socketpair(AF_UNIX,SOCK_DGRAM|SOCK_NONBLOCK,0,p)<0)return;while(send(p[0],"",0,0)>=0)one();}}
// Pages that only are looked at: they cost tables, not memory.
static void looks(int i){for(int n=0;n<1;n++){char*b=mmap(0,1L<<36,PROT_READ,MAP_PRIVATE|MAP_ANONYMOUS|MAP_NORESERVE,-1,0);if(b==MAP_FAILED)return;for(long k=0;k<1L<<36;k+=2<<20){*(volatile char*)(b+k);one();}}}
// Each such page is a mapping of its own in the confined process.
static void single(int i){char*b=mmap(0,1L<<30,PROT_READ,MAP_PRIVATE|MAP_ANONYMOUS|MAP_NORESERVE,-1,0);if(b==MAP_FAILED)return;for(long k=0;k<29000;k++){*(volatile char*)(b+k*4096);one();}}
static void same(int i){int f=open("/tmp/h1",O_RDWR|O_CREAT,0644);ftruncate(f,4096);for(long k=0;k<30000;k++){char*b=mmap((char*)0x1000000000+k*(2<<20),4096,PROT_READ,MAP_SHARED|MAP_FIXED,f,0);if(b==MAP_FAILED)return;*(volatile char*)b;one();}}
static void args(int i){if(i%2)usleep(1);static char*a[20],*e[]={0};a[0]="hoard";a[1]="sit";for(int k=2;k<18;k++){a[k]=malloc(120000);memset(a[k],'x',119999);a[k][119999]=0;}one();execve("/usr/local/bin/hoard",a,e);}
static void files(int i){for(;;){int f=i%4==0?eventfd(0,0):i%4==1?timerfd_create(1,0):i%4==2?epoll_create1(0):inotify_init();if(f<0)return;one();}}
static void*sleeper(void*x){one();for(;;)pause();}
static void threads(int i){pthread_t t;pthread_attr_t a;pthread_attr_init(&a);pthread_attr_setstacksize(&a,16384);while(!pthread_create(&t,&a,sleeper,0));}
static void groups(int i){static gid_t g[65536];for(int k=0;k<65536;k++)g[k]=k+i;setgroups(65536,g);one();}
int main(int c,char**a){char*m=a[1],n[300];if(!strcmp(m,"sit"))for(;;)pause();
  signal(SIGPIPE,SIG_IGN);struct rlimit r={1<<20,1<<20};setrlimit(RLIMIT_NOFILE,&r);
  made=mmap(0,4096,3,MAP_SHARED|MAP_ANONYMOUS,-1,0);puts("begins");fflush(stdout);
#define C(k) if(!strcmp(m,#k))crowd(k);
  C(vmas)C(pipes)C(socks)C(dgrams)C(looks)C(single)C(same)C(args)C(files)C(threads)C(groups)
  int f=open("/tmp/h",O_RDWR|O_CREAT,0644);
  if(!strcmp(m,"truncate"))for(;;){pwrite(f,big,1,0);TRY(ftruncate(f,0));}
  if(!strcmp(m,"rewrite")){int p[2];pipe(p);for(;;){TRY(pwrite(f,big,4096,0));fallocate(f,FALLOC_FL_PUNCH_HOLE|FALLOC_FL_KEEP_SIZE,0,4096);}}
  if(!strcmp(m,"locks"))for(long i=0;;i+=2){struct flock l={.l_type=F_WRLCK,.l_start=i,.l_len=1};TRY(fcntl(f,F_SETLK,&l));}
  if(!strcmp(m,"links"))for(long i=0;;i++){memset(n,'n',250);sprintf(n,"/tmp/l%0240ld",i);TRY(link("/tmp/h",n));}
  if(!strcmp(m,"symlinks")){static char t[4000];memset(t,'t',3999);for(long i=0;;i++){sprintf(n,"/tmp/s%ld",i);TRY(symlink(t,n));}}
  if(!strcmp(m,"empty"))for(long i=0;;i++){sprintf(n,"/tmp/e%0240ld",i);TRY(mknod(n,S_IFREG|0644,0));}
  if(!strcmp(m,"holes"))for(long i=0;;i++)TRY(pwrite(f,big,1,i<<21));
  if(!strcmp(m,"sems"))for(;;)TRY(semget(IPC_PRIVATE,250,0600));
  if(!strcmp(m,"shms"))for(;;)TRY(shmget(IPC_PRIVATE,4096,0600));
  if(!strcmp(m,"msgs"))for(;;){int q;TRY(q=msgget(IPC_PRIVATE,0600));struct{long t;char x[8000];}b={1};while(!msgsnd(q,&b,8000,IPC_NOWAIT));}
  if(!strcmp(m,"watches")){int w=inotify_init();for(long i=0;;i++){sprintf(n,"/tmp/w%ld",i);mkdir(n,0755);TRY(inotify_add_watch(w,n,IN_ALL_EVENTS));}}
  if(!strcmp(m,"events")){int w=inotify_init1(O_NONBLOCK);inotify_add_watch(w,"/tmp",IN_ALL_EVENTS);for(;;){TRY(rename("/tmp/h","/tmp/hh"));rename("/tmp/hh","/tmp/h");}}
  puts("WRONG kind");return 1;}
