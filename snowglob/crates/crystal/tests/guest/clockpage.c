// clockpage [hold|fill]: is the page that all processes of a machine share for their clock there, and can it be written as the vDSO
// writes it? hold: wait 0.3 s first, so that the machine can be copied meanwhile. fill: first fill memory files up to the end, then
// let a child do it: the page must not need memory then.
#define _GNU_SOURCE
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
static int check(void){
  FILE*f=fopen("/proc/self/maps","r");char l[256];int there=0;
  while(f&&fgets(l,sizeof l,f))there|=!strncmp(l,"6fffffffc000-",13)&&strstr(l,"[vvar_vclock]");
  if(f)fclose(f);
  if(!there){printf("no clock page\n");return 1;}
  volatile unsigned long*w=(unsigned long*)0x6fffffffc000;
  unsigned long v=*w;__atomic_compare_exchange_n(w,(unsigned long*)&v,v,0,__ATOMIC_ACQ_REL,__ATOMIC_ACQUIRE);
  struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);
  printf("ok clockpage\n");return 0;
}
int main(int c,char**a){
  if(c>1&&!strcmp(a[1],"hold")){struct timespec t={0,300000000};nanosleep(&t,0);}
  if(c>1&&!strcmp(a[1],"fill")){
    int fd=memfd_create("fill",0);long n=0;static char b[1<<16];memset(b,1,sizeof b);
    while(write(fd,b,sizeof b)==sizeof b)n++;
    printf("filled %ld KiB\n",n*64);fflush(stdout);
    pid_t k=fork();if(!k){execl("/t","/t",(char*)0);_exit(9);}
    int st=0;waitpid(k,&st,0);
    if(!WIFEXITED(st)||WEXITSTATUS(st)){printf("child ended with %#x\n",st);return 1;}
    return 0;
  }
  return check();
}
