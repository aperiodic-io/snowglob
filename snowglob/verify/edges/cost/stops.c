// Guest of cost.sh: what a stop costs in which our kernel reads and writes the registers, ns.
// stops N: N calls that always come to us; N/8 first writes to fresh pages; both print the best of 5 parts. The answers are checked.
#include <stdio.h>
#include <stdlib.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>
static double now(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec*1e9+t.tv_nsec;}
int main(int c,char**v){
  long n=atol(v[1]),bad=0;double call=1e18,page=1e18;pid_t me=syscall(SYS_getsid,0);
  for(int k=0;k<5;k++){
    double t=now();for(long i=0;i<n;i++)bad+=syscall(SYS_getsid,0)!=me;t=(now()-t)/n;if(t<call)call=t;
    long m=n/8;volatile char*p=mmap(0,m<<12,PROT_READ|PROT_WRITE,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);
    t=now();for(long i=0;i<m;i++)p[i<<12]=i;t=(now()-t)/m;if(t<page)page=t;
    for(long i=0;i<m;i++)bad+=p[i<<12]!=(char)i;munmap((void*)p,m<<12);
  }
  printf("%.0f %.0f %ld\n",call,page,bad);return bad!=0;}
