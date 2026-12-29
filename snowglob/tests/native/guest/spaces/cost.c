// Time of a few calls that base/promises.patch touches.
#define _GNU_SOURCE
#include <stdio.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
static double t(void){struct timespec s;clock_gettime(1,&s);return s.tv_sec*1e6+s.tv_nsec/1e3;}
int main(){int p[2],d[2];char b[4096]={0};socketpair(1,1,0,p);socketpair(1,2,0,d);int m=memfd_create("x",2);int N=20000;double a=t();
for(int i=0;i<N;i++){write(p[0],b,64);read(p[1],b,64);}double e=t();printf("stream %.2f",(e-a)/N);a=t();for(int i=0;i<N;i++){write(d[0],b,64);read(d[1],b,64);}e=t();printf(" dgram %.2f",(e-a)/N);
a=t();for(int i=0;i<N;i++)pwrite(m,b,4096,(i&63)*4096);e=t();printf(" memfd write %.2f",(e-a)/N);a=t();for(int i=0;i<500;i++){if(!fork())_exit(0);wait(0);}e=t();printf(" fork %.0f",(e-a)/500);
a=t();for(int i=0;i<N;i++){int v=1;setsockopt(p[0],1,9,&v,4);}e=t();printf(" setsockopt %.2f us\n",(e-a)/N);}
