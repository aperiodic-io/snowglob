// At the limit of open files a call that needs a new number fails before it does anything: no file is made or emptied, and a
// connection stays in the queue.
#include "own.h"
static long size(const char*p){struct stat s;return stat(p,&s)?-errno:s.st_size;}
#define FAILS(c,e) do{errno=0;long r_=(long)(c);CHECK(r_==-1&&errno==(e),"got %ld, errno %d",r_,errno);}while(0)
int main(){char d[]="/tmp/nofdXXXXXX",b[8]={0};if(!mkdtemp(d)||chdir(d))return 3;
 int f=SYS(open("a",O_RDWR|O_CREAT,0644));SYS(write(f,"abcdefgh",8));
 int l=SYS(socket(AF_UNIX,SOCK_STREAM,0)),c=SYS(socket(AF_UNIX,SOCK_STREAM,0));struct sockaddr un={AF_UNIX,"q"};
 SYS(bind(l,&un,4));SYS(listen(l,4));SYS(connect(c,&un,4));SYS(write(c,"abc",3));
 struct rlimit o,z;SYS(getrlimit(RLIMIT_NOFILE,&o));z=o;z.rlim_cur=1;SYS(setrlimit(RLIMIT_NOFILE,&z));
 FAILS(open("new",O_RDWR|O_CREAT,0644),EMFILE);CHECK(size("new")==-ENOENT,"%ld",size("new"));
 FAILS(open("a",O_WRONLY|O_TRUNC),EMFILE);CHECK(size("a")==8,"%ld bytes are left",size("a"));
 FAILS(open("nothing",O_RDONLY),EMFILE);FAILS(open("",O_RDONLY),ENOENT);FAILS(accept(l,0,0),EMFILE);FAILS(accept4(l,0,0,1),EINVAL);
 SYS(setrlimit(RLIMIT_NOFILE,&o));SYS(fcntl(l,F_SETFL,O_NONBLOCK));int s=accept(l,0,0);CHECK(s>=0,"the connection is still there: %d, errno %d",s,errno);
 CHECK(read(s,b,8)==3&&!strcmp(b,"abc"));unlink("a");unlink("q");unlink("new");if(chdir("/")||rmdir(d)){}DONE();}
