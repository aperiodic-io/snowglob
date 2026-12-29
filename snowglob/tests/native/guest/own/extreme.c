// Calls about memory with lengths and addresses whose sum wraps. A process that asks for nonsense gets an errno, or dies of what it
// did to itself; its machine lives on. Before, one mmap ended the machine, or gave out an address that is none.
#include "own.h"
#include <netinet/in.h>
#include <sys/inotify.h>
#include <sys/ipc.h>
#include <sys/shm.h>
static const unsigned long V[]={0,1,4095,4096,65536,1ul<<31,(1ul<<47)-4096,1ul<<47,(1ul<<63)-4096,1ul<<63,-(1ul<<31),-65536ul,-8192ul,-4096ul,-1ul};
enum{N=sizeof V/sizeof*V};
static long all;
// Every pair of extremes as ADDRESS and LENGTH. A child for each: some of these calls take our own memory away.
#define SWEEP(name,...) do{for(int i=0;i<N;i++){pid_t p=fork();if(!p){alarm(20);for(int j=0;j<N;j++){pid_t q=fork();unsigned long a=V[i],l=V[j];if(!q){(void)a;(void)l;__VA_ARGS__;_exit(0);}waitpid(q,0,0);}_exit(0);}\
 if(reap(p))died++;all+=N;}CHECK(!died,name ": %d did not come back",died);died=0;}while(0)
int main(){int died=0;long pg=4096;unsigned long top=1ul<<47;int f=open("extreme.f",O_RDWR|O_CREAT|O_TRUNC,0600);ftruncate(f,8192);
 errno=0;void*p=mmap((void*)-4096ul,8192,1,MAP_PRIVATE|MAP_ANONYMOUS|MAP_32BIT,-1,0);CHECK(p!=MAP_FAILED&&(unsigned long)p+8192<=1ul<<31,"%p %s: a hint that is none is no error",p,strerror(errno));
 errno=0;p=mmap((void*)-4096ul,8192,1,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);CHECK(p!=MAP_FAILED&&(unsigned long)p<top,"%p %s",p,strerror(errno));
 for(int k=0;k<4;k++){unsigned long l=(unsigned long[]){-4096ul,-65536ul,-8192ul,1ul<<63}[k];errno=0;p=mmap(0,l,0,MAP_PRIVATE|MAP_ANONYMOUS|MAP_NORESERVE,-1,0);CHECK(p==MAP_FAILED&&errno==ENOMEM,"length %#lx: %p %s",l,p,strerror(errno));}
 errno=0;p=mmap(0,-1ul,0,MAP_PRIVATE|MAP_ANONYMOUS|MAP_NORESERVE,-1,0);CHECK(p==MAP_FAILED&&errno==ENOMEM,"length 2^64-1: %p %s",p,strerror(errno));
 int id=shmget(IPC_PRIVATE,8192,IPC_CREAT|0600);char*m=anon(65536);
 SWEEP("mmap",syscall(SYS_mmap,a,l,0,MAP_PRIVATE|MAP_ANONYMOUS|MAP_NORESERVE,-1,0));
 SWEEP("mmap, 32 bits",syscall(SYS_mmap,a,l,3,MAP_PRIVATE|MAP_ANONYMOUS|MAP_32BIT,-1,0));
 SWEEP("mmap, fixed",syscall(SYS_mmap,a,l,0,MAP_PRIVATE|MAP_ANONYMOUS|MAP_FIXED|MAP_NORESERVE,-1,0));
 SWEEP("mmap, not over others",syscall(SYS_mmap,a,l,0,MAP_PRIVATE|MAP_ANONYMOUS|MAP_FIXED_NOREPLACE|MAP_NORESERVE,-1,0));
 SWEEP("mmap, length and place in a file",syscall(SYS_mmap,0,l,1,MAP_SHARED,f,a);syscall(SYS_mmap,0,l,1,MAP_PRIVATE,f,a&~4095ul));
 SWEEP("munmap",munmap((void*)a,l));SWEEP("mprotect",mprotect((void*)a,l,1));
 SWEEP("mremap, from",syscall(SYS_mremap,a,l,pg,1,0);syscall(SYS_mremap,a,pg,l,1,0));
 SWEEP("mremap, to",syscall(SYS_mremap,m,l,pg,3,a);syscall(SYS_mremap,m,pg,l,3,a);syscall(SYS_mremap,m,l,a,1,0);syscall(SYS_mremap,m,pg,l,0,0));
 SWEEP("madvise",for(int k=0;k<26;k++)madvise((void*)a,l,k));
 SWEEP("msync, mincore, mlock",msync((void*)a,l,MS_SYNC);mincore((void*)a,l,(void*)m);mlock((void*)a,l);munlock((void*)a,l));
 SWEEP("shmat",syscall(SYS_shmat,id,a,0);syscall(SYS_shmat,id,a,SHM_RND);shmctl(shmget(IPC_PRIVATE,l,0600),IPC_RMID,0));
 SWEEP("brk",syscall(SYS_brk,a);syscall(SYS_brk,(long)sbrk(0)+l));
 SWEEP("places in a file",syscall(SYS_fallocate,f,3,a,l);syscall(SYS_pread64,f,m,l,a);syscall(SYS_pwrite64,f,m,l&4095,a);syscall(SYS_sync_file_range,f,a,l,7);syscall(SYS_fadvise64,f,a,l,4);syscall(SYS_lseek,f,a,1));
 // A control message with nothing in it: the length was looked at after the bytes were read (found by difffuzz, 53798add).
 {int u=SYS(socket(AF_INET,SOCK_DGRAM,0));struct sockaddr_in at={AF_INET,htons(9001),{htonl(INADDR_LOOPBACK)}};SYS(bind(u,(void*)&at,sizeof at));
  for(int t=0;t<2;t++)for(int l=0;l<4;l++){char c[24]={0};struct cmsghdr*h=(void*)c;h->cmsg_len=16+l;h->cmsg_level=IPPROTO_IP;h->cmsg_type=t?IP_TTL:IP_TOS;struct iovec v={"ab",2};
   struct msghdr q={&at,sizeof at,&v,1,c,l?24:16,0};errno=0;long r=sendmsg(u,&q,MSG_DONTWAIT);int e=errno;int want=t||l!=1?-1:2;CHECK(r==want&&(r>0||e==EINVAL),"%s with %d bytes: %ld %s",t?"IP_TTL":"IP_TOS",l,r,strerror(e));}}
 // A watcher that could not be made takes nothing from the one there is (72ca9b19).
 {int w=SYS(inotify_init1(IN_NONBLOCK));SYS(inotify_add_watch(w,".",IN_CREATE));struct rlimit o,n;getrlimit(RLIMIT_NOFILE,&o);n=o;n.rlim_cur=w+1;setrlimit(RLIMIT_NOFILE,&n);
  while(dup(0)>=0);int x=inotify_init1(0),e=errno;setrlimit(RLIMIT_NOFILE,&o);char b[4096];close(open("seen",O_CREAT|O_WRONLY,0600));unlink("seen");CHECK(x<0&&e==EMFILE,"%d %s",x,strerror(e));CHECK(read(w,b,4096)>0,"the older watcher hears: %s",strerror(errno));}
 // A timer of processor time that never comes (68292e89).
 {timer_t t;struct sigevent v={.sigev_notify=SIGEV_NONE};struct itimerspec i={{0},{0x7fffffffffffffff,0}},o;SYS(timer_create(CLOCK_PROCESS_CPUTIME_ID,&v,&t));SYS(timer_settime(t,0,&i,0));SYS(timer_gettime(t,&o));CHECK(o.it_value.tv_sec>1000000000,"%ld s left",(long)o.it_value.tv_sec);}
 shmctl(id,IPC_RMID,0);CHECK(all==14*N*N,"%ld pairs",all);DONE();}
