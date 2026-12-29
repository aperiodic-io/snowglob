// faultcal: user/system time this host charges per page fault. A child that only stores to 1000 inherited pages should
// need ~1 us of user time; whatever it is charged beyond that is fault entry/exit booked as "user" (tick accounting, VM).
#include <stdio.h>
#include <stdlib.h>
#include <sys/mman.h>
#include <sys/resource.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
static double now(){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec*1e6+t.tv_nsec/1e3;}
int main(){ size_t n=1000; char*p=mmap(0,n*4096,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0); for(size_t i=0;i<n;i++)p[i*4096]=1;
 double t0=now(); int k=1000; for(int j=0;j<k;j++){ pid_t c=fork(); if(!c){ for(size_t i=0;i<n;i++)p[i*4096]=2; _exit(0);} waitpid(c,0,0);} 
 struct rusage r; getrusage(RUSAGE_CHILDREN,&r); printf("fork+1000 CoW faults: wall %.0f us, user %.0f us, sys %.0f us\n",(now()-t0)/k,r.ru_utime.tv_usec/1e0/k+r.ru_utime.tv_sec*1e6/k,(r.ru_stime.tv_usec+r.ru_stime.tv_sec*1e6)/k);
}
