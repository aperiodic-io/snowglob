// Guests that take the host's memory without writing any of their own: what our kernel maps for them costs page tables, records of
// mappings in the host's kernel and lists in ours. Ways 1 and 2 of the parallel session, 3 to 5 of the faults session's attack.
#define _GNU_SOURCE
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#define PIECES 28000L
static char*area(long n){char*b=mmap(0,n,PROT_READ,MAP_PRIVATE|MAP_ANONYMOUS|MAP_NORESERVE,-1,0);if(b==MAP_FAILED)_exit(3);return b;}
static void look(char*b,long n,long step){for(long k=0;k<n;k++)(void)*(volatile char*)(b+k*step);}
static int spawn_at(int i){int p=fork();if(p<0)usleep(20000);return p;}
static long us(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec*1000000+t.tv_nsec/1000;}
static int up(const void*a,const void*b){long d=*(long*)a-*(long*)b;return (d>0)-(d<0);}
int main(int c,char**v){char*m=v[1];
  if(!strcmp(m,"timer")){                        // how late a timer of 10 ms is, us
    static long l[400];usleep(500000);for(int i=0;i<400;i++){long t=us();usleep(10000);l[i]=us()-t-10000;}qsort(l,400,8,up);
    printf("late p50 %ld p99 %ld max %ld us\n",l[200],l[396],l[399]);return 0;}
  else if(!strcmp(m,"looks")||!strcmp(m,"single")){   // one byte in every 2 MB; or single pages, each a mapping of its own
    int s=*m=='s';long n=s?29000:PIECES,step=s?4096:2<<20;for(int i=0;i<40;i++)if(!spawn_at(i)){look(area(n*step),n,step);for(;;)pause();}}
  else if(!strcmp(m,"rest")){                    // look and exit, while others live: the process we keep for reuse is still full
    for(int i=0;i<12;i++)if(!spawn_at(i)){for(;;){int p=fork();if(!p){look(area(PIECES*(2<<20)),PIECES,2<<20);_exit(0);}if(p<0)usleep(5000);else waitpid(p,0,0);}}}
  else if(!strcmp(m,"heirs")){                   // one looks, then each child makes the next and touches nothing
    look(area(PIECES*(2<<20)),PIECES,2<<20);
    for(;;){long r;asm volatile("syscall":"=a"(r):"a"(57):"rcx","r11","memory");if(r<0||r>0)for(;;)asm volatile("syscall":"=a"(r):"a"(34):"rcx","r11","memory");}}
  else if(!strcmp(m,"punch")){                   // a file, every other page of it unmapped again
    int f=open("/tmp/f",O_RDWR|O_CREAT,0600);static char b[1<<20];memset(b,1,sizeof b);for(int i=0;i<24;i++)if(write(f,b,sizeof b)!=sizeof b)_exit(4);
    for(int i=0;i<40;i++)if(!spawn_at(i)){for(;;){char*a=mmap(0,24<<20,PROT_READ,MAP_SHARED,f,0);if(a==MAP_FAILED)for(;;)pause();look(a,6144,4096);for(long k=1;k<6144;k+=2)if(munmap(a+k*4096,4096))for(;;)pause();}}}
  else if(!strcmp(m,"laps"))for(int i=0;;i++){char*p=area(PIECES*(2<<20));look(p,PIECES,2<<20);if(!i){puts("mapped");fflush(stdout);}usleep(20000);munmap(p,PIECES*(2<<20));}  // again and again: for many copies
  else if(!strcmp(m,"lone"))look(area(PIECES*(2<<20)),PIECES,2<<20);  // one process, for many machines side by side
  else if(!strcmp(m,"sparse")){                  // a page of its own in every 2 MB, for snapshots
    char*a=mmap(0,3000L*(2<<20),3,MAP_PRIVATE|MAP_ANONYMOUS|MAP_NORESERVE,-1,0);for(long k=0;k<3000;k++)a[k*(2<<20)]=1;}
  else if(!strcmp(m,"pace")){                    // 8 processes that want 5 times what there is, again and again: slower, and right
    for(int i=0;i<8;i++)if(!spawn_at(i)){char*a=area(4000L*(2<<20));for(int r=0;r<5;r++)look(a,4000,2<<20);_exit(0);}
    int st,bad=0;while(wait(&st)>0)bad+=st!=0;printf("%s pace\n",bad?"WRONG":"ok");return bad!=0;}
  else if(!strcmp(m,"cuts")){                    // every other page taken out by munmap alone, no fault in between, until Linux refuses
    int f=open("/tmp/f",O_RDWR|O_CREAT,0600);static long b[512];long bad=0,cut=0;for(long i=0;i<6144;i++){for(int k=0;k<512;k++)b[k]=i*1000+k;if(write(f,b,4096)!=4096)_exit(4);}
    static long*a[22];for(int j=0;j<22;j++){a[j]=mmap(0,24<<20,PROT_READ,MAP_SHARED,f,0);for(long i=0;i<6144;i++)bad+=a[j][i*512]!=i*1000;}
    int full=0;for(int j=0;j<22&&!full;j++)for(long i=1;i<6144;i+=2,cut++)if(munmap(a[j]+i*512,4096)){full=1;break;}
    for(int j=0;j<22;j++)for(long i=0;i<6144;i+=2)bad+=a[j][i*512+9]!=i*1000+9;
    printf("%s cuts: %ld taken out, %s\n",bad?"WRONG":"ok",cut,full?"then refused":"never refused");return bad!=0;}
  else if(!strcmp(m,"honest")){                  // a program with much memory, in 8 processes: must not be slowed down
    char*a=mmap(0,24<<20,3,MAP_SHARED|MAP_ANONYMOUS,-1,0);for(int i=0;i<8;i++)if(!spawn_at(i)){for(int r=0;r<400;r++)for(long k=0;k<6144;k++)a[k*4096+i]++;_exit(0);}
    int st,bad=0;while(wait(&st)>0)bad+=st!=0;for(long k=0;k<6144;k++)for(int i=0;i<8;i++)bad+=a[k*4096+i]!=(char)400;printf("%s honest\n",bad?"WRONG":"ok");return bad!=0;}
  printf("started\n");fflush(stdout);for(;;)pause();}
