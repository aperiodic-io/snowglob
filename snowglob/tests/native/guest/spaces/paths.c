#define _GNU_SOURCE
#include <fcntl.h>
#include <stdio.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#include <signal.h>
#include <sys/socket.h>
static double now(){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec*1e6+t.tv_nsec/1e3;}
#define B(name,n,x) do{double best=1e18;for(int k=0;k<15;k++){double t=now();for(int i=0;i<n;i++){x;}t=(now()-t)/n;if(t<best)best=t;}printf("%-14s %8.3f us\n",name,best);}while(0)
int main(){struct stat s;char b[99];mkdir("/tmp/a",0755);mkdir("/tmp/a/b",0755);mkdir("/tmp/a/b/c",0755);close(creat("/tmp/a/b/c/f",0644));int sv[2];socketpair(AF_UNIX,SOCK_STREAM,0,sv);
B("getppid",3000,getppid());B("stat",3000,stat("/tmp/a/b/c/f",&s));B("stat missing",3000,stat("/tmp/a/b/c/g",&s));B("open close",3000,close(open("/tmp/a/b/c/f",O_RDONLY)));B("proc open",2000,close(open("/proc/self/stat",O_RDONLY)));
B("create unlink",2000,{close(creat("/tmp/a/n",0644));unlink("/tmp/a/n");});B("rename",2000,{rename("/tmp/a/b/c/f","/tmp/a/f");rename("/tmp/a/f","/tmp/a/b/c/f");});B("mkdir rmdir",2000,{mkdir("/tmp/a/n",0755);rmdir("/tmp/a/n");});B("getcwd",3000,getcwd(b,99));B("kill 0",3000,kill(getpid(),0));B("socketpair io",2000,{write(sv[0],b,1);read(sv[1],b,1);});
B("fork wait",100,{int p=fork();if(!p)_exit(0);waitpid(p,0,0);});B("vfork wait",100,{int p=vfork();if(!p)_exit(0);waitpid(p,0,0);});}
