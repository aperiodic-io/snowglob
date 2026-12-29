// timeout: 20
// shmat with SHM_EXEC: programs that make their code in shared memory. The mode says who may; the superuser always may.
#include "own.h"
#include <sys/ipc.h>
#include <sys/shm.h>
static void modes(int uid){
  bad_=0;if(uid){SYS(setgid(uid));SYS(setuid(uid));}
  for(int m=0;m<8;m++){
    int id=shmget(IPC_PRIVATE,4096,IPC_CREAT|m<<6);CHECK(id>=0,"shmget %o",m);
    char*p=shmat(id,0,SHM_EXEC);int may=uid?m==7:1;
    CHECK((p!=(void*)-1)==!!may&&(may||errno==EACCES),"uid %d, mode %o, to write and run",uid,m);
    if(p!=(void*)-1){
      // mov eax,N; ret: made, run, changed and run again, also through a mapping that can only be read and run.
      char*q=shmat(id,0,SHM_EXEC|SHM_RDONLY);CHECK(q!=(void*)-1,"a second place");
      for(int n=7;n<10;n++){memcpy(p,(char[]){0xb8,n,0,0,0,0xc3},6);int a=((int(*)(void))p)(),b=((int(*)(void))q)();CHECK(a==n&&b==n,"ran %d %d, not %d",a,b,n);}
      int k=fork();if(!k){*q=1;_exit(0);}int st;waitpid(k,&st,0);CHECK(WIFSIGNALED(st)&&WTERMSIG(st)==SIGSEGV,"a write where only reading is allowed: %x",st);
    }
    p=shmat(id,0,SHM_EXEC|SHM_RDONLY);may=uid?(m&5)==5:1;CHECK((p!=(void*)-1)==!!may,"uid %d, mode %o, to read and run",uid,m);
    SYS(shmctl(id,IPC_RMID,0));
  }
  DONE();
}
int main(){for(int u=0;u<2;u++){int st,k=fork();if(!k)modes(u*1000);waitpid(k,&st,0);CHECK(st==0,"uid %d: %x",u*1000,st);}DONE();}
