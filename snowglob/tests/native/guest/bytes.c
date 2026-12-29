// Small writes to the command's own output. `pk output` (pk/src/output.rs) looks at what arrives.
// bytes many N: N writes of one byte, every 1000th to standard error. bytes ask: for each byte of input "a", 100 us later "b", no newline.
// bytes die SEED: a child writes byte after byte and is killed; then the number it had reached. bytes spin: nothing but work.
#define _GNU_SOURCE
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
static long now(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec*1000000000l+t.tv_nsec;}
int main(int a,char**v){
  if(!strcmp(v[1],"spin"))for(;;)asm volatile("pause");
  if(!strcmp(v[1],"many")){long n=atol(v[2]);for(long i=0;i<n;i++){char c='a'+i%26;if(write(i%1000==999?2:1,&c,1)!=1)return 1;}return 0;}
  if(!strcmp(v[1],"ask")){char c;while(read(0,&c,1)==1){if(write(1,"a",1)!=1)return 1;for(long t=now();now()-t<100000;);if(write(1,"b",1)!=1)return 1;}return 0;}
  if(!strcmp(v[1],"die")){
    volatile long*n=mmap(0,4096,3,MAP_SHARED|MAP_ANONYMOUS,-1,0);srand(atoi(v[2]));int p=fork();
    if(!p)for(;;){char c='a'+*n%26;if(write(1,&c,1)!=1)return 1;++*n;}
    usleep(500+rand()%4000);kill(p,9);waitpid(p,0,0);dprintf(2,"%ld",*n);return 0;}
  return 2;
}
