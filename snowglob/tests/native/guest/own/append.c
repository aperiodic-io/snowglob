// timeout: 20
// A file opened for appending keeps what it has, whichever call writes: cat of busybox and of coreutils try sendfile or copy_file_range first and
// write only if those say no. Without that "no", `cat a >> b` overwrote the start of b and ended with 0.
#include "own.h"
#include <fcntl.h>
#include <sys/sendfile.h>
#include <sys/syscall.h>
#include <sys/uio.h>
static int bad;
static void put(const char*p,const char*s){int f=open(p,O_CREAT|O_TRUNC|O_WRONLY,0644);if(write(f,s,strlen(s))!=(long)strlen(s))_exit(9);close(f);}
static void look(const char*what,long r,long want,int err,const char*file){
  int e=r<0?errno:0;char b[99]={0};int f=open("/tmp/ap.out",O_RDONLY);if(read(f,b,98)<0)_exit(9);close(f);
  int ok=r==want&&e==err&&!strcmp(b,file);bad+=!ok;printf("%s %s: %ld errno %d \"%s\"\n",ok?"ok":"NO",what,r,e,b);
}
static long copy(int i,long*oi,int o,long*oo,long n,int fl){return syscall(SYS_copy_file_range,i,oi,o,oo,n,fl);}
int main(){
  for(int later=0;later<2;later++){
    long at=0;int o,i;struct iovec v[2]={{"ab",2},{"cd",2}};int p[2];
#define T(what,call,want,err,file) put("/tmp/ap.out","0123456789");put("/tmp/ap.in","abcd");i=open("/tmp/ap.in",O_RDONLY);\
    o=open("/tmp/ap.out",O_WRONLY|(later?0:O_APPEND));if(later)fcntl(o,F_SETFL,O_APPEND);at=0;errno=0;{long r=call;look(what,r,want,err,file);}close(i);close(o);
#define OLD "0123456789"
    T("write",write(o,"abcd",4),4,0,OLD"abcd")
    T("writev",writev(o,v,2),4,0,OLD"abcd")
    T("pwrite",pwrite(o,"abcd",4,0),4,0,OLD"abcd")
    T("sendfile",sendfile(o,i,0,4),-1,EINVAL,OLD)
    T("sendfile from an offset",sendfile(o,i,&at,4),-1,EINVAL,OLD)
    T("sendfile of nothing",sendfile(o,i,0,0),-1,EINVAL,OLD)
    T("sendfile, bad pointer",syscall(SYS_sendfile,o,i,8,4),-1,EFAULT,OLD)
    T("copy_file_range",copy(i,0,o,0,4,0),-1,EBADF,OLD)
    T("copy_file_range to an offset",copy(i,0,o,&at,4,0),-1,EBADF,OLD)
    T("copy_file_range, bad pointer",copy(i,(long*)8,o,0,4,0),-1,EFAULT,OLD)
    T("copy_file_range, unknown flag",copy(i,0,o,0,4,1),-1,EINVAL,OLD)
    T("splice",(pipe(p),write(p[1],"abcd",4),syscall(SYS_splice,p[0],0,o,0,4,0)),-1,EINVAL,OLD)
  }
  // Without the flag they write where the file stands.
  int later=0;(void)later;put("/tmp/ap.out","0123456789");put("/tmp/ap.in","abcd");int i=open("/tmp/ap.in",O_RDONLY),o=open("/tmp/ap.out",O_WRONLY);
  errno=0;look("sendfile without O_APPEND",sendfile(o,i,0,4),4,0,"abcd456789");
  unlink("/tmp/ap.out");unlink("/tmp/ap.in");return bad!=0;
}
