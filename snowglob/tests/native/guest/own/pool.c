// Small mappings are given out by the confined process from a pool with a page of books (stub/pool.h). A program doesn't know of it:
// what it says about a range of addresses must not touch the books, or later mappings lie over memory that is in use.
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>
#include <stdlib.h>
#define P 4096ul
static char*area(void){char*p=mmap(0,P,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);if(p==MAP_FAILED){puts("NO: mmap");exit(1);}return p;}
static int maps(void){int n=0,c;FILE*f=fopen("/proc/self/maps","r");while((c=getc(f))!=EOF)n+=c=='\n';fclose(f);return n;}
// `advice` for all addresses from 2 MB below a small mapping to 2 MB above it, holes included. Our own memory in there is written again at once.
static int wide(int advice,const char*name){
  enum{N=100};static char*a[2*N];int bad=0;
  for(int i=0;i<N;i++){a[i]=area();*(long*)a[i]=i+1;}
  char*lo=a[0],*hi=a[0];for(int i=0;i<N;i++){if(a[i]<lo)lo=a[i];if(a[i]>hi)hi=a[i];}
  // Only as far as our own pages reach, one page more on both sides: nothing else of the program lies there.
  madvise(lo-P,hi-lo+3*P,advice);
  for(int i=0;i<N;i++)*(long*)a[i]=i+1;
  for(int i=N;i<2*N;i++){a[i]=area();*(long*)a[i]=i+1;}
  for(int i=0;i<2*N;i++)if(*(long*)a[i]!=i+1)bad++;
  for(int i=0;i<2*N;i++)for(int j=0;j<i;j++)if(a[i]==a[j])bad++;
  printf("%s %s: %d of %d areas lie over another\n",bad?"NO":"ok",name,bad,2*N);
  for(int i=0;i<2*N;i++)munmap(a[i],P);
  return bad;
}
// A program that says something about each small area and gives it back, for ever: it must not grow with every round. Ours keeps some hundred pages.
static int grows(int how,const char*name){
  char*keep[8];for(int i=0;i<8;i++)keep[i]=area();
  int before=maps();
  for(int i=0;i<100000;i++){char*p=area();*p=1;if(how)madvise(p,P,how);else mprotect(p,P,1);munmap(p,P);}
  int after=maps(),bad=after>before+1500;
  printf("%s %s 100000 times: %d mappings, then %d\n",bad?"NO":"ok",name,before,after);
  for(int i=0;i<8;i++)munmap(keep[i],P);
  return bad;
}
int main(void){setbuf(stdout,0);
  int b=wide(MADV_DONTNEED,"DONTNEED")+wide(MADV_FREE,"FREE");
  b+=grows(0,"mprotect")+grows(MADV_DONTNEED,"DONTNEED");
  return b?1:0;}
