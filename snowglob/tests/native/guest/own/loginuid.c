// timeout: 20
// /proc/self/loginuid as pam_loginuid of Debian and Fedora uses it, which sshd, login and cron need: without it the session is refused.
#include "own.h"
#include <fcntl.h>
static long get(void){char b[32]={0};int f=open("/proc/self/loginuid",O_RDONLY);if(f<0||read(f,b,31)<1)return -2;close(f);return strtol(b,0,10);}
static long put(int f,const char*s){lseek(f,0,SEEK_SET);errno=0;return write(f,s,strlen(s));}
int main(){
  setbuf(stdout,0);int f=open("/proc/self/loginuid",O_RDWR|O_NOFOLLOW);CHECK(f>=0);
  CHECK(get()==4294967295,"%ld",get());
  errno=0;CHECK(!ftruncate(f,0),"%d",errno);
  CHECK(put(f,"x")==-1&&errno==EINVAL,"%d",errno);
  CHECK(put(f,"-5")==-1&&errno==EINVAL,"%d",errno);
  CHECK(put(f,"1000")==4,"%d",errno);CHECK(get()==1000,"%ld",get());
  // Children have it, and what a child sets stays its own.
  int k=fork(),st;if(!k){bad_=0;CHECK(get()==1000,"child: %ld",get());
    int g=open("/proc/self/loginuid",O_RDWR);long r=put(g,"7\n");CHECK(r==2&&get()==7,"%ld %d %ld",r,errno,get());
    char p[64];snprintf(p,64,"/proc/%d/loginuid",getppid());g=open(p,O_RDWR);CHECK(g>=0&&put(g,"8")==-1&&errno==EPERM,"%d",errno);DONE();}
  SYS(waitpid(k,&st,0));CHECK(st==0,"%x",st);CHECK(get()==1000,"%ld",get());
  // It outlives exec.
  k=fork();if(!k){execl("/bin/sh","sh","-c","read n < /proc/self/loginuid; [ \"$n\" = 1000 ]",(char*)0);_exit(9);}
  SYS(waitpid(k,&st,0));CHECK(st==0,"%x",st);
  // Once set, only who controls the audit may change it.
  k=fork();if(!k){bad_=0;struct{unsigned v;int p;}h={0x20080522,0};unsigned d[6];SYS(syscall(SYS_capget,&h,d));d[0]&=~(1u<<30);d[1]&=~(1u<<30);SYS(syscall(SYS_capset,&h,d));
    int g=open("/proc/self/loginuid",O_RDWR);CHECK(put(g,"9")==-1&&errno==EPERM,"%d",errno);CHECK(get()==1000,"%ld",get());DONE();}
  SYS(waitpid(k,&st,0));CHECK(st==0,"%x",st);
  DONE();
}
