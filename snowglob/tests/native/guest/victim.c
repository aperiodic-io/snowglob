// victim SECS: small ordinary steps (1 MB of new memory, a file, a child, a pipe). Prints steps, the 99th percentile and the worst step in us.
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
static double now(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec*1e6+t.tv_nsec/1e3;}
static int cmp(const void*a,const void*b){double x=*(double*)a-*(double*)b;return x<0?-1:x>0;}
int main(int c,char**v){static double d[1000000];long n=0;double end=now()+atof(v[1])*1e6,t;static char b[65536];
  while((t=now())<end&&n<1000000){char*p=mmap(0,1<<20,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);for(int i=0;i<1<<20;i+=4096)p[i]=1;munmap(p,1<<20);
    int f=open("/tmp/v",O_CREAT|O_TRUNC|O_RDWR,0600);write(f,b,65536);close(f);int q[2];pipe(q);int k=fork();if(!k){write(q[1],b,1);_exit(0);}read(q[0],b,1);waitpid(k,0,0);close(q[0]);close(q[1]);d[n++]=now()-t;}
  qsort(d,n,8,cmp);printf("%ld %.0f %.0f\n",n,d[n*99/100],d[n-1]);return 0;}
