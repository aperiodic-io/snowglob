// What is not offered, and with which error it is refused.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <sched.h>
#include <stdio.h>
#include <string.h>
#include <sys/mount.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <unistd.h>
#define P(x) do{errno=0;long r=x;printf("%-50s %ld %s\n",#x,r,r<0?strerrorname_np(errno):"");}while(0)
int main(){unshare(CLONE_NEWNS);mount(0,"/",0,MS_REC|MS_PRIVATE,0);mkdir("/tmp/a",0755);mount("t","/tmp/a","tmpfs",0,0);P(unshare(0x80));P(open("/proc/self/ns/net",0));P(setns(0,0));P(mount(0,"/tmp/a",0,MS_SHARED,0));P(mount("/tmp/a","/mnt",0,MS_MOVE,0));P(mount("t","/mnt","tmpfs",0,"size=1m"));P(mount("o","/mnt","overlay",0,"lowerdir=/bin,upperdir=/tmp/a,workdir=/tmp/a"));P(mount("o","/mnt","cgroup2",0,0));P(mount("o","/mnt","sysfs",0,0));P(mount("o","/mnt","mqueue",0,0));P(mount(0,"/tmp/a",0,MS_REMOUNT|MS_RDONLY,0));P(syscall(SYS_fsopen,"tmpfs",0));P(syscall(SYS_open_tree,-100,"/bin",1));P(syscall(442,-100,"/",0,0,0));}
