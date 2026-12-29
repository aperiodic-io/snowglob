// Per-stop cost primitive: two processes pinned to one CPU ping-pong a byte over pipes.
// Each round-trip forces context switches; with PR_SPEC force-disable the kernel issues IBPB on each
// switch between the two distinct mm's. argv[1]=force (0/1), argv[2]=roundtrips, argv[3]=rounds.
#define _GNU_SOURCE
#include <sched.h>
#include <sys/prctl.h>
#include <unistd.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>
#include <sys/wait.h>
#include <string.h>
#ifndef PR_SET_SPECULATION_CTRL
#define PR_SET_SPECULATION_CTRL 53
#define PR_SPEC_STORE_BYPASS 0
#define PR_SPEC_INDIRECT_BRANCH 1
#define PR_SPEC_FORCE_DISABLE 8
#endif
static void pin(int cpu){cpu_set_t s;CPU_ZERO(&s);CPU_SET(cpu,&s);sched_setaffinity(0,sizeof s,&s);}
static void lock_spec(void){
  if(prctl(PR_SET_SPECULATION_CTRL,PR_SPEC_INDIRECT_BRANCH,PR_SPEC_FORCE_DISABLE,0,0))perror("ib");
  if(prctl(PR_SET_SPECULATION_CTRL,PR_SPEC_STORE_BYPASS,PR_SPEC_FORCE_DISABLE,0,0))perror("ssb");
}
static int cmp(const void*a,const void*b){double x=*(const double*)a,y=*(const double*)b;return x<y?-1:x>y?1:0;}
int main(int argc,char**argv){
  int force=atoi(argv[1]); long N=atol(argv[2]); int R=atoi(argv[3]);
  int a[2],b[2]; if(pipe(a)||pipe(b)){perror("pipe");return 1;}
  pid_t pid=fork();
  if(pid==0){ pin(0); if(force)lock_spec(); char c;
    for(;;){ if(read(a[0],&c,1)!=1)_exit(0); if(write(b[1],&c,1)!=1)_exit(0);} }
  pin(0); if(force)lock_spec(); char c='x';
  // warm up
  for(long i=0;i<10000;i++){ if(write(a[1],&c,1)!=1)break; if(read(b[0],&c,1)!=1)break; }
  double per[64];
  for(int r=0;r<R;r++){
    struct timespec t0,t1; clock_gettime(CLOCK_MONOTONIC,&t0);
    for(long i=0;i<N;i++){ if(write(a[1],&c,1)!=1)break; if(read(b[0],&c,1)!=1)break; }
    clock_gettime(CLOCK_MONOTONIC,&t1);
    double ns=(t1.tv_sec-t0.tv_sec)*1e9+(t1.tv_nsec-t0.tv_nsec);
    per[r]=ns/N; // ns per round-trip (2 context switches)
  }
  kill(pid,9); waitpid(pid,0,0);
  qsort(per,R,sizeof(double),cmp);
  double p50=per[R/2], p99=per[(R*99)/100>=R?R-1:(R*99)/100];
  printf("force=%d rounds=%d ns/roundtrip p50=%.0f p99=%.0f (per-switch ~p50/2=%.0f)\n",force,R,p50,p99,p50/2);
  return 0;
}
