// inotify tells what happened, in order, also to a process on another CPU that waits
#include "own.h"
#include <sys/inotify.h>
#include <sys/ioctl.h>
static char out[4000];static const char*nm[]={"ACCESS","MODIFY","ATTRIB","CLOSE_WRITE","CLOSE_NOWRITE","OPEN","MOVED_FROM","MOVED_TO","CREATE","DELETE","DELETE_SELF","MOVE_SELF","","UNMOUNT","Q_OVERFLOW","IGNORED"};
static char*get(int f){char b[4096]__attribute__((aligned(8)));int n,o=0;out[0]=0;while((n=read(f,b,sizeof b))>0)for(int i=0;i<n;){struct inotify_event*e=(void*)(b+i);for(int k=0;k<16;k++)if(e->mask>>k&1)o+=sprintf(out+o,"%d:%s%s%s%s ",e->wd,nm[k],e->mask&IN_ISDIR?"/":"",e->len?"=":"",e->len?e->name:"");i+=sizeof*e+e->len;}return out;}
#define IS(s) do{char*g=get(f);CHECK(!strcmp(g,s),"\n     got      %s\n     expected %s",g,s);}while(0)
static _Atomic int go_;static void*wr(void*a){for(int i=0;i<2000;i++){char n[32];sprintf(n,"d/f%d",i);close(open(n,O_CREAT|O_WRONLY,0600));}return 0;}
int main(){mkdir("d",0700);int f=SYS(inotify_init1(IN_NONBLOCK)),a=SYS(inotify_add_watch(f,"d",IN_ALL_EVENTS));CHECK(a==1);char c[9];CHECK(read(f,c,9)==-1&&errno==EAGAIN);struct pollfd p={f,POLLIN};CHECK(!poll(&p,1,0));
 int x=open("d/x",O_CREAT|O_RDWR,0600);CHECK(poll(&p,1,0)==1);int q=0;ioctl(f,FIONREAD,&q);CHECK(q==64,"FIONREAD %d",q);IS("1:CREATE=x 1:OPEN=x ");
 write(x,"abc",3);write(x,"abc",3);IS("1:MODIFY=x ");lseek(x,0,0);read(x,c,3);IS("1:ACCESS=x ");ftruncate(x,1);close(x);IS("1:MODIFY=x 1:CLOSE_WRITE=x ");
 close(open("d/x",O_RDONLY));IS("1:OPEN=x 1:CLOSE_NOWRITE=x ");close(open("d/x",O_WRONLY|O_TRUNC));IS("1:OPEN=x 1:MODIFY=x 1:CLOSE_WRITE=x ");
 chmod("d/x",0644);IS("1:ATTRIB=x ");int b=SYS(inotify_add_watch(f,"d/x",IN_ALL_EVENTS));CHECK(b==2);CHECK(inotify_add_watch(f,"d/x",IN_ALL_EVENTS)==2,"the same file, the same number");
 rename("d/x","d/y");IS("1:MOVED_FROM=x 1:MOVED_TO=y 2:MOVE_SELF ");link("d/y","d/z");IS("2:ATTRIB 1:CREATE=z ");unlink("d/z");IS("2:ATTRIB 1:DELETE=z ");
 x=open("d/y",O_RDONLY);IS("1:OPEN=y 2:OPEN ");unlink("d/y");IS("2:ATTRIB 1:DELETE=y ");close(x);get(f);CHECK(strstr(out,"2:CLOSE_NOWRITE 2:DELETE_SELF 2:IGNORED "),"%s",out);
 mkdir("d/s",0700);IS("1:CREATE/=s ");symlink("q","d/l");IS("1:CREATE=l ");unlink("d/l");rmdir("d/s");IS("1:DELETE=l 1:DELETE/=s ");
 close(open("d/o",O_CREAT|O_WRONLY,0600));close(open("d/n",O_CREAT|O_WRONLY,0600));b=inotify_add_watch(f,"d/o",IN_DELETE_SELF|IN_ONESHOT);get(f);rename("d/n","d/o");IS("1:MOVED_FROM=n 1:MOVED_TO=o 3:DELETE_SELF 3:IGNORED ");
 CHECK(inotify_rm_watch(f,77)==-1&&errno==EINVAL);SYS(inotify_rm_watch(f,a));IS("1:IGNORED ");close(open("d/w",O_CREAT|O_WRONLY,0600));IS("");
 CHECK(inotify_add_watch(f,"d",0)==-1&&errno==EINVAL);CHECK(inotify_add_watch(f,"none",IN_OPEN)==-1&&errno==ENOENT);CHECK(inotify_add_watch(f,"d/w",IN_OPEN|IN_ONLYDIR)==-1&&errno==ENOTDIR);CHECK(inotify_add_watch(0,"d",IN_OPEN)==-1&&errno==EINVAL);
 {int g=inotify_init();inotify_add_watch(g,"d",IN_CREATE);pthread_t t=go(wr,0);int n=0,bad=0;char B[4096];while(n<2000){int r=read(g,B,sizeof B);if(r<=0)break;for(int i=0;i<r;){struct inotify_event*e=(void*)(B+i);bad+=atoi(e->name+1)!=n++;i+=sizeof*e+e->len;}}pthread_join(t,0);CHECK(n==2000&&!bad,"another thread makes 2000 files: %d told, %d out of order",n,bad);}
 DONE();}
