// The second reviewer's hostile guests: second MODE [ARG]. A mode that must live prints one line "ok ..." or "WRONG ...".
// The words are those of crates/dome/stub/abi.h and stub.c.
#define _GNU_SOURCE
#include <fcntl.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <ucontext.h>
#include <unistd.h>
#define CTL 0x710000000000ul
#define CTL_SIZE 0x8000ul
static void put(const char*p,const void*d,size_t n){int f=open(p,O_CREAT|O_TRUNC|O_WRONLY,0644);if(write(f,d,n)!=(ssize_t)n)_exit(9);close(f);}

// Whatever a program writes into the pages it shares with our kernel, its descriptors stay where the calls put them; and any position in a
// large directory that it asks for has an end. A word there once was the position (see docs/lab/shortcuts.md).
static int forge(void){
  static unsigned char b[65536];int bad=0,n=0;long x;
  put("/tmp/f",b,sizeof b);mkdir("/tmp/big",0755);
  for(int i=0;i<2500;i++){char p[80];sprintf(p,"/tmp/big/%040d",i);close(open(p,O_CREAT|O_WRONLY,0644));}
  for(int r=0;r<200;r++,n++){
    int f=open("/tmp/f",O_RDONLY),d=open("/tmp/big",O_RDONLY|O_DIRECTORY);if(r&1){close(f);f=open("/tmp/f",O_RDONLY);}
    if(read(f,b,64)!=64)bad++;
    // Behind the words that stub.c needs for the way back, up to the signal stack. Bit 63: "alive", 62: "closed".
    for(int l=0;l<4;l++)for(int o=136;o<4096;o+=8)*(volatile uint64_t*)(CTL+l*CTL_SIZE+o)=1ul<<63|(r%3==0?1ul<<62:0)|(1000+r);
    if((x=lseek(f,0,SEEK_CUR))!=64){if(!bad++)printf("round %d: the file is at %ld, not 64\n",r,x);}
    if((x=lseek(d,0,SEEK_CUR))!=0){if(!bad++)printf("round %d: the directory is at %ld, not 0\n",r,x);}
    close(f);close(d);
  }
  int d=open("/tmp/big",O_RDONLY|O_DIRECTORY);unsigned long at[]={0,1,7,24,2501,65536,1ul<<31,(1ul<<40)-1,1ul<<62};
  for(int i=0;i<9;i++){lseek(d,at[i],SEEK_SET);int k=0;while((x=syscall(SYS_getdents64,d,b,sizeof b))>0&&k<10000)for(long e=0;e<x;e+=*(unsigned short*)(b+e+16))k++;if(k>2502||!i&&k!=2502)bad++,printf("from %lu: %d entries\n",at[i],k);}
  printf("%s forge: %d rounds, %d wrong\n",bad?"WRONG":"ok",n,bad);return 0;
}
// Calls on files opened for reading, and what they must answer. Says how many there were.
static int calls(void){
  static char b[4096];memset(b,'x',sizeof b);put("/tmp/c",b,sizeof b);int bad=0;long n=0;struct stat s;
  #define IS(want,call) (n++,bad+=(call)!=(want))
  for(int r=0;r<200;r++){
    int f=open("/tmp/c",O_RDONLY|O_CLOEXEC);n++;
    IS(0,syscall(SYS_fstat,f,&s));bad+=s.st_size!=4096;IS(1,fcntl(f,F_GETFD));IS(0,fcntl(f,F_SETFD,0));IS(0,fcntl(f,F_GETFD));IS(0,fcntl(f,F_GETFL)&3);
    IS(100,read(f,b,100));IS(50,pread(f,b,50,4046));IS(100,lseek(f,0,SEEK_CUR));IS(4000,lseek(f,4000,SEEK_SET));IS(96,read(f,b,100));IS(0,read(f,b,100));IS(0,close(f));IS(-1,close(f));
    int d=open("/tmp",O_RDONLY|O_DIRECTORY);n++;n++;bad+=syscall(SYS_getdents64,d,b,sizeof b)<=0;memset(b,'x',sizeof b);IS(0,syscall(SYS_getdents64,d,b,sizeof b));memset(b,'x',sizeof b);IS(0,close(d));
  }
  printf("%s calls: %ld made\n",bad?"WRONG":"ok",n);return 0;
}
int main(int a,char**v){
  const char*m=a>1?v[1]:"";
  if(!strcmp(m,"forge"))return forge();
  if(!strcmp(m,"calls"))return calls();
  if(!strcmp(m,"hello")){puts("ok hello");return 0;}
  return 2;
}
