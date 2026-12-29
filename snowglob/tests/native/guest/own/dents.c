// getdents (78), by which C libraries before 2.28 read every folder (Ubuntu 18.04, Debian 9, CentOS 7), beside getdents64: the same names, kinds, positions and rules, in the old layout.
#include "own.h"
#include <dirent.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/mman.h>
#include <pthread.h>
struct e{unsigned long ino,off;char kind;char name[80];};
static char D[64];
// Reads up to max entries by calls of len bytes, by the old call, the new one, or both in turn. -errno on failure.
static int rd(int f,int how,int len,struct e*o,int max){static __thread char b[1<<17];int n=0;for(int k=0;;k++){int old=how==2?k&1:how;memset(b,0x5a,len);long r=syscall(old?SYS_getdents:SYS_getdents64,f,b,len);
  if(r<0)return -errno;if(!r)return n;
  for(long a=0;a<r;){unsigned short l=*(unsigned short*)(b+a+16);if(l<24||l%8||a+l>r)return -1000;if(n<max){struct e*x=o+n;memset(x,0,sizeof*x);x->ino=*(long*)(b+a);x->off=*(long*)(b+a+8);
    x->kind=old?b[a+l-1]:b[a+18];char*s=b+a+(old?18:19);if(memchr(s,0,l-(old?19:19))==0)return -1001;snprintf(x->name,80,"%s",s);if(l!=((20+strlen(s)+7)&~7))return -1002;n++;}a+=l;}}}
static int same(struct e*a,struct e*b,int n){for(int i=0;i<n;i++)if(a[i].ino!=b[i].ino||a[i].off!=b[i].off||a[i].kind!=b[i].kind||strcmp(a[i].name,b[i].name))return i+1;return 0;}
static struct e A[5000],B[5000];
static void both(const char*d,int want){int f=open(d,O_RDONLY|O_DIRECTORY),n=rd(f,0,65536,A,5000);
  CHECK(want<0||n==want,"%s: %d entries by the new call",d,n);
  int sizes[]={65536,1000,120,1<<17};for(int s=0;s<4;s++)for(int how=1;how<3;how++){lseek(f,0,0);int m=rd(f,how,sizes[s],B,5000),x=m==n?same(A,B,n):0;
    CHECK(m==n&&!x,"%s, %d bytes, %s: %d of %d entries, differs at %d (%s, %s; kinds %d, %d)",d,sizes[s],how==1?"old":"in turn",m,n,x,x?A[x-1].name:"",x?B[x-1].name:"",x?A[x-1].kind:0,x?B[x-1].kind:0);}
  // A place that one call told is good for the other.
  if(n>4){lseek(f,A[n/2].off,0);int m=rd(f,1,65536,B,5000);CHECK(m==n-n/2-1&&!same(A+n/2+1,B,m),"%s: from the middle %d",d,m);}
  close(f);
  // A folder just opened: the first call of all is the old one, the second the new one.
  f=open(d,O_RDONLY|O_DIRECTORY);int m=rd(f,2,200,B,5000);CHECK(m==n&&!same(A,B,n),"%s: just opened, in turn: %d of %d",d,m,n);close(f);
  f=open(d,O_RDONLY|O_DIRECTORY);char b[200];syscall(SYS_getdents64,f,b,100);long p=lseek(f,0,1);m=rd(f,1,65536,B,5000);int k=0;while(k<n&&A[k].off!=p)k++;CHECK(m==n-k-1&&!same(A+k+1,B,m),"%s: new, then old: %d after %d",d,m,k);close(f);}
static void*many(void*x){struct e a[64],b[64];long bad=0;for(int i=0;i<300;i++){int f=open(D,O_RDONLY);int n=rd(f,i%3,i%2?100:4096,a,64);lseek(f,0,0);int m=rd(f,1,4096,b,64);bad+=n!=m||same(a,b,n);close(f);}return (void*)bad;}
int main(){strcpy(D,"/tmp/dentsXXXXXX");if(!mkdtemp(D)||chdir(D))return 1;mkdir("sub",0755);close(open("file",O_CREAT|O_WRONLY,0644));symlink("x","link");mkfifo("fifo",0600);close(open("a-name-of-thirty-one-characters",O_CREAT,0600));
  for(int i=1;i<20;i++){char n[32];memset(n,'n',i);n[i]=0;close(open(n,O_CREAT|O_WRONLY,0600));}
  both(D,26);for(int i=0;i<26;i++){int w=!strcmp(A[i].name,"sub")||A[i].name[0]=='.'?DT_DIR:!strcmp(A[i].name,"link")?DT_LNK:!strcmp(A[i].name,"fifo")?DT_FIFO:DT_REG;CHECK(A[i].kind==w,"%s: kind %d",A[i].name,A[i].kind);}
  pthread_t t[4];void*r;for(long i=0;i<4;i++)pthread_create(t+i,0,many,0);for(int i=0;i<4;i++){pthread_join(t[i],&r);CHECK(!r,"%ld of 300 differ on a thread",(long)r);}
  mkdir("big",0755);chdir("big");for(int i=0;i<3000;i++){char n[64];sprintf(n,"%d-and-some-more-characters-%d",i,i);close(open(n,O_CREAT|O_WRONLY,0600));}chdir("..");both("big",3002);
  int f=open(D,O_RDONLY);char b[4096];
  for(int len=0;len<24;len+=23){long x=syscall(SYS_getdents,f,b,len);CHECK(x<0&&errno==EINVAL,"%d bytes: %ld %d",len,x,errno);}
  CHECK(syscall(SYS_getdents,f,b,24)==24,"24 bytes hold one");lseek(f,0,0);
  char*g=mmap(0,8192,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);munmap(g+4096,4096);CHECK(syscall(SYS_getdents,f,g+4096,4096)<0&&errno==EFAULT,"no memory: %d",errno);
  lseek(f,0,0);long x=syscall(SYS_getdents,f,g+4096-24,24);CHECK(x==24,"up to the last byte of a page: %ld",x);
  while(syscall(SYS_getdents,f,b,4096)>0);CHECK(syscall(SYS_getdents,f,b,4096)==0,"at the end 0");CHECK(syscall(SYS_getdents,f,b,24)==0,"at the end 0 in a short buffer");
  int q=open("file",O_RDONLY);CHECK(syscall(SYS_getdents,q,b,4096)<0&&errno==ENOTDIR,"a file: %d",errno);CHECK(syscall(SYS_getdents,99,b,4096)<0&&errno==EBADF,"no descriptor: %d",errno);
  int p=open("/proc/self/task",O_RDONLY),n=rd(p,1,4096,A,5000);CHECK(n==3,"/proc/self/task: %d",n);
  chdir("/");char c[100];sprintf(c,"rm -rf %s",D);system(c);DONE();}
