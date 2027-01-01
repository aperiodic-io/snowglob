// gettime: what clock_gettime(CLOCK_MONOTONIC) costs through the vDSO, ns per call: p50 and p99 of 200 batches of 20,000 calls.
// Prints WRONG if a read is ever less than the one before it.
#include <stdio.h>
#include <stdlib.h>
#include <time.h>
static long ns(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec*1000000000l+t.tv_nsec;}
static int up(const void*a,const void*b){double x=*(const double*)a,y=*(const double*)b;return (x>y)-(x<y);}
int main(void){
  enum{B=200,N=20000};static double per[B];long last=ns(),back=0;
  for(int b=0;b<B;b++){long t0=ns(),t=t0;for(int i=0;i<N;i++){t=ns();back+=t<last;last=t;}per[b]=(double)(t-t0)/N;}
  qsort(per,B,sizeof *per,up);
  printf("%s gettime %.2f %.2f %ld\n",back?"WRONG":"ok",per[B/2],per[B*99/100],back);return back!=0;
}
