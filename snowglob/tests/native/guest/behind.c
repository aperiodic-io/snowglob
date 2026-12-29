// behind [ROUNDS]: a process sleeps while others replace pages it has mapped, more often than our kernel remembers. The other file takes the
// place of each page that goes, so an old mapping shows something else: "other", or an old page of the file.
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <unistd.h>
static int h;
static void new(int f,const char*s){char b[4096]={0};if(ftruncate(f,0)||ftruncate(f,4096))abort();strcpy(b,"other");if(write(h,b,4096)!=4096)abort();strcpy(b,s);if(pwrite(f,b,4096,0)!=4096)abort();}
static int file(const char*n){return open(n,O_RDWR|O_CREAT|O_TRUNC,0644);}
// One that still runs is told of each page as it goes, and then there is nothing left to be behind with.
static void asleep(int pid){char n[32],b[256],*e;do{sprintf(n,"/proc/%d/stat",pid);int d=open(n,O_RDONLY),k=read(d,b,255);close(d);if(k<=0)abort();b[k]=0;e=strrchr(b,')');}while(!e||e[2]!='S');}
int main(int c,char**a){int pid,n=c>1?atoi(a[1]):20000,f=file("/tmp/bf"),g=file("/tmp/bg"),r[2],w[2],st;h=file("/tmp/bh");char x=0,want[16];
  new(f,"old f");new(g,"old g");if(pipe(r)||pipe(w))abort();
  char*p=mmap(0,4096,PROT_READ,MAP_SHARED,f,0),*q=mmap(0,4096,PROT_READ,MAP_PRIVATE,g,0);sprintf(want,"%05d",n-1);
  if(!(pid=fork())){volatile char t=p[0]+q[0];(void)t;if(write(w[1],&x,1)!=1||read(r[0],&x,1)!=1)_exit(2);
    int ok=!strcmp(p,want)&&!strcmp(q,"new g");printf("%s behind: after %d replaced pages it reads \"%.12s\" and \"%.12s\"\n",ok?"ok":"WRONG",n,p,q);fflush(stdout);_exit(!ok);}
  if(read(w[0],&x,1)!=1)return 2;
  asleep(pid);
  new(g,"new g");for(int i=0;i<n;i++){char s[16];if(i%1000==0&&(ftruncate(h,0)||lseek(h,0,SEEK_SET)))abort();sprintf(s,"%05d",i);new(f,s);}
  if(write(r[1],&x,1)!=1)return 2;wait(&st);return st!=0;}
