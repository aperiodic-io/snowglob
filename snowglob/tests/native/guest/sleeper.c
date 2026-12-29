// sleeper MS ROUNDS: how late does a program wake that has slept for MS? Before each sleep it reads 1 MB, as a program does that has something to do.
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
static long now(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec*1000000000l+t.tv_nsec;}
static int by(const void*a,const void*b){long x=*(long*)a,y=*(long*)b;return (x>y)-(x<y);}
int main(int c,char**a){long w=atof(a[1])*1e6;int n=atoi(a[2]);long*l=malloc(n*sizeof*l),x=0,early=0;char*b=malloc(1<<20);memset(b,1,1<<20);
  for(int i=0;i<n;i++){for(int k=0;k<1<<20;k+=64)x+=b[k];struct timespec t={w/1000000000,w%1000000000};long e=now()+w;nanosleep(&t,0);l[i]=now()-e;early+=l[i]<0;}
  qsort(l,n,sizeof*l,by);printf("%s sleeper: %s ms, %d times: late by %.3f ms (median), %.3f (p90), %.3f at most; %ld too early\n",early?"WRONG":"ok",a[1],n,l[n/2]/1e6,l[n*9/10]/1e6,l[n-1]/1e6,early);return early!=0||!x;}
