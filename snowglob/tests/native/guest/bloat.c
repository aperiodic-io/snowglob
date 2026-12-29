// bloat FILE_MB COUNT: writes a file of FILE_MB, then starts COUNT children one after the other that each fill 200 MB and end.
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <unistd.h>
int main(int c,char**a){static char b[1<<20];memset(b,7,sizeof b);int f=open("/tmp/bloat",O_CREAT|O_TRUNC|O_WRONLY,0644);
  for(int i=atoi(a[1]);i--;)if(write(f,b,sizeof b)!=sizeof b){puts("WRONG bloat: write");return 1;}
  for(int i=atoi(a[2]);i--;){int p=fork(),s;if(!p){size_t n=200<<20;char*m=mmap(0,n,3,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);if(m==MAP_FAILED)_exit(1);memset(m,i+1,n);_exit(m[n/2]!=(char)(i+1));}
    waitpid(p,&s,0);if(s){printf("WRONG bloat: child %x\n",s);return 1;}}
  puts("ok bloat");return 0;}
