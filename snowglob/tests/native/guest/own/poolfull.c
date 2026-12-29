// The books of small mappings (stub/pool.h) have to be closed when a program says something about their area itself. That takes a page of
// memory after a fork. There is none: the call fails, and nothing is half done. Later, with room again, the same call works, the free
// pages of the area go, and no mapping lies over another. Run with little memory (PK_MB=64).
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <unistd.h>
#define P 4096ul
#define N 100
#define X 60 // The pool begins with the 32nd small mapping.
static char*a[2*N];
static char*area(void){char*p=mmap(0,P,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);if(p==MAP_FAILED){puts("NO: mmap");exit(1);}return p;}
static long size(void){char b[64]={0};int f=open("/proc/self/statm",O_RDONLY);read(f,b,63);close(f);return atol(b);}
static int child(void){
  int z=open("/dev/zero",O_RDONLY);size_t big=1ul<<30,n=0;
  char*fill=mmap(0,big,3,MAP_PRIVATE|MAP_ANONYMOUS|MAP_NORESERVE,-1,0);if(fill==MAP_FAILED){puts("NO: no address space");return 1;}
  // A write by the program itself would end it; one by the kernel is refused.
  while(n<big){ssize_t r=read(z,fill+n,P);if(r<=0)break;n+=r;}
  int r=mprotect(a[X],P,1),e=errno;long full=size();
  munmap(fill,big);long before=size();
  int again=mprotect(a[X],P,1);long after=size();munmap(a[X],P);
  int bad=0;for(int i=0;i<N;i++)if(i!=X&&*(long*)a[i]!=i+1)bad++;
  a[X]=area();*(long*)a[X]=X+1;for(int i=N;i<2*N;i++){a[i]=area();*(long*)a[i]=i+1;}
  for(int i=0;i<2*N;i++)if(*(long*)a[i]!=i+1)bad++;
  int ok=n<big&&r==-1&&e==ENOMEM&&!again&&before-after>50&&!bad;
  printf("%s: memory full after %zu MiB, mprotect %d (errno %d), with room again %d, and %ld pages less; %d areas wrong\n",ok?"ok":"NO",n>>20,r,r?e:0,again,before-after,bad);
  return !ok;
}
int main(void){setbuf(stdout,0);
  for(int i=0;i<N;i++){a[i]=area();*(long*)a[i]=i+1;}
  int s;if(!fork())_exit(child());wait(&s);return s!=0;}
