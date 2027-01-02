// gettime: what clock_gettime(CLOCK_MONOTONIC) costs through the vDSO, ns per call: p50 and p99 of 200 batches of 20,000 calls.
// Prints WRONG if a read is ever less than the one before it. Then the same for getppid, 50 batches of 2,000: each call leaves
// the guest and enters it again, through `Go::load`, which writes the clock page.
#include <stdio.h>
#include <stdlib.h>
#include <time.h>
#include <unistd.h>
#include <sys/syscall.h>
static long ns(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec*1000000000l+t.tv_nsec;}
static int up(const void*a,const void*b){double x=*(const double*)a,y=*(const double*)b;return (x>y)-(x<y);}
int main(void){
  enum{B=200,N=20000,C=50,M=2000};static double per[B],call[C];long last=ns(),back=0;
  for(int b=0;b<B;b++){long t0=ns(),t=t0;for(int i=0;i<N;i++){t=ns();back+=t<last;last=t;}per[b]=(double)(t-t0)/N;}
  for(int b=0;b<C;b++){long t0=ns();for(int i=0;i<M;i++)syscall(SYS_getppid);long t=ns();back+=t<last;last=t;call[b]=(double)(t-t0)/M;}
  qsort(per,B,sizeof *per,up);qsort(call,C,sizeof *call,up);
  printf("%s gettime %.2f %.2f %ld\n",back?"WRONG":"ok",per[B/2],per[B*99/100],back);
  printf("%s getppid %.2f %.2f %ld\n",back?"WRONG":"ok",call[C/2],call[C*99/100],back);return back!=0;
}
