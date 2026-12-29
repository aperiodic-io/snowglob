// A child that shares the memory but not the descriptors (vfork, posix_spawn) closes and opens descriptors with the numbers its parent uses.
#define _GNU_SOURCE
#include <fcntl.h>
#include <pthread.h>
#include <sched.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
static volatile int halt;static volatile long bad,rounds,kids;static char names[8][32];
static double now(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec+t.tv_nsec/1e9;}
static void*reader(void*x){int i=(long)x;char b[3000];while(!halt){int fd=open(names[i],O_RDONLY);struct stat s;if(fd<0){bad++;continue;}
  for(int k=0;k<3;k++){int n=read(fd,b,1000);if(n!=1000||b[0]!='a'+i||b[999]!='a'+i)__sync_fetch_and_add(&bad,1);usleep(k?0:20);}
  if(fstat(fd,&s)||s.st_size!=3000+i)__sync_fetch_and_add(&bad,1);if(close(fd))__sync_fetch_and_add(&bad,1);__sync_fetch_and_add(&rounds,1);}return 0;}
static int kid(void*x){for(int fd=3;fd<20;fd++)close(fd);_exit(0);}
static void*spawner(void*x){static char st[4][65536]__attribute__((aligned(16)));char*top=st[(long)x]+65536;while(!halt){int p=clone(kid,top,CLONE_VM|CLONE_VFORK|SIGCHLD,0);if(p<0){bad++;break;}waitpid(p,0,0);__sync_fetch_and_add(&kids,1);}return 0;}
int main(int c,char**v){for(int i=0;i<8;i++){sprintf(names[i],"/tmp/gf%d",i);char b[3008];memset(b,'a'+i,3008);int f=open(names[i],O_CREAT|O_TRUNC|O_WRONLY,0644);write(f,b,3000+i);close(f);}
  pthread_t t[8];for(long i=0;i<8;i++)pthread_create(&t[i],0,i<6?reader:spawner,(void*)(i<6?i:i-6));double e=now()+3;while(now()<e)usleep(10000);halt=1;for(int i=0;i<8;i++)pthread_join(t[i],0);
  printf("%s vfork: %ld files read, %ld children, %ld bad\n",bad?"WRONG":"ok",rounds,kids,bad);return bad!=0;}
