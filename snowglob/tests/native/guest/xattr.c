// xattr: the 12 calls for extended attributes exist. A file system without them may say so (EOPNOTSUPP, ENODATA), but programs like
// `ls -l` and Python's shutil.copy2 give up at ENOSYS.
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <sys/xattr.h>
#include <unistd.h>
static int bad;
#define IS(x) do{errno=0;long g=(x);if(g<0&&errno!=EOPNOTSUPP&&errno!=ENODATA){bad++;perror("  " #x);}}while(0)
int main(void){const char*f="/tmp/xa",*n="user.a";char b[64];int d=open(f,O_CREAT|O_RDWR,0644);
  IS(setxattr(f,n,"value",5,0));IS(lsetxattr(f,n,"value",5,0));IS(fsetxattr(d,n,"value",5,0));
  IS(getxattr(f,n,b,64));IS(lgetxattr(f,n,b,64));IS(fgetxattr(d,n,b,64));
  IS(listxattr(f,b,64));IS(llistxattr(f,b,64));IS(flistxattr(d,b,64));
  IS(removexattr(f,n));IS(lremovexattr(f,n));IS(fremovexattr(d,n));
  unlink(f);printf("%s xattr\n",bad?"WRONG":"ok");return bad!=0;}
