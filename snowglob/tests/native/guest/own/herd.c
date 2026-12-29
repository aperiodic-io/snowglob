// many that wait for the same thing at the same time: nobody wakes the others in circles, everybody gets on
#include "own.h"
#include <sys/sem.h>
#include <sys/msg.h>
#include <sys/file.h>
#define N 8
static pid_t k[N];
static void all(const char*w,void(*f)(int)){for(int i=0;i<N;i++)if(!(k[i]=fork())){alarm(6);f(i);_exit(0);}}
static void end(const char*w){int bad=0;for(int i=0;i<N;i++)bad+=reap(k[i])!=0;CHECK(!bad,"%s: %d of %d did not get on",w,bad,N);}
static int id,p[2],lf;
static void fw(int i){int f=open("ff",O_WRONLY);if(f<0||write(f,"x",1)!=1)_exit(1);}
static void fr(int i){int f=open("ff",O_RDONLY);if(f<0)_exit(1);}
static void sem(int i){for(int n=0;n<50;n++){struct sembuf d={0,-1,0},u={0,1,0};if(semop(id,&d,1)||semop(id,&u,1))_exit(1);}}
static void semz(int i){struct sembuf z={0,0,0};if(semop(id,&z,1))_exit(1);}
static void mq(int i){struct{long t;char c[8];}m;for(int n=0;n<50;n++)if(msgrcv(id,&m,8,i+1,0)!=8)_exit(1);}
static void fl(int i){for(int n=0;n<50;n++){int f=open("lock",O_RDWR);if(flock(f,LOCK_EX))_exit(1);sched_yield();if(flock(f,LOCK_UN))_exit(1);close(f);}}
static void pl(int i){for(int n=0;n<50;n++){struct flock l={.l_type=F_WRLCK};if(fcntl(lf,F_SETLKW,&l))_exit(1);sched_yield();l.l_type=F_UNLCK;fcntl(lf,F_SETLK,&l);}}
static void pw(int i){char b[4000];memset(b,'a'+i,4000);for(int n=0;n<50;n++)if(write(p[1],b,4000)!=4000)_exit(1);}
static void ep(int i){int e=epoll_create1(0);struct epoll_event v={EPOLLIN|(i%2?EPOLLET:0)};epoll_ctl(e,EPOLL_CTL_ADD,p[0],&v);if(epoll_wait(e,&v,1,-1)!=1)_exit(1);}
static void po(int i){struct pollfd q={p[0],POLLIN};if(poll(&q,1,-1)!=1)_exit(1);}
int main(){alarm(25);mkfifo("ff",0600);
 for(int r=0;r<20;r++){all("w",fw);ms(r%4);int f=open("ff",O_RDONLY);char c;int n=0;while(n<N&&read(f,&c,1)>=0)n++;int bad=0;for(int i=0;i<N;i++)bad+=reap(k[i])!=0;if(bad||r==19)CHECK(!bad,"%d writers open a FIFO: %d",N,bad);close(f);if(bad)break;}
 {all("r",fr);ms(3);int f=open("ff",O_WRONLY);end("readers open a FIFO");close(f);}
 id=semget(IPC_PRIVATE,1,0600);all("s",sem);ms(3);{struct sembuf u={0,1,0};semop(id,&u,1);}end("semaphore");{all("z",semz);ms(3);struct sembuf d={0,-1,0};semop(id,&d,1);}end("semaphore becomes 0");semctl(id,0,IPC_RMID);
 id=msgget(IPC_PRIVATE,0600);all("m",mq);{struct{long t;char c[8];}m={1};for(int n=0;n<50;n++)for(int i=0;i<N;i++){m.t=N-i;SYS(msgsnd(id,&m,8,0));}}end("messages by type");msgctl(id,IPC_RMID,0);
 close(open("lock",O_CREAT|O_RDWR,0600));lf=open("lock",O_RDWR);all("f",fl);end("flock");all("p",pl);end("record locks");
 SYS(pipe(p));fcntl(p[1],F_SETPIPE_SZ,4096);all("p",pw);{char b[4096];int n=0,r;while(n<N*50*4000&&(r=read(p[0],b,sizeof b))>0)n+=r;CHECK(n==N*50*4000);}end("writers to one pipe");
 all("e",ep);ms(5);write(p[1],"x",1);end("epoll on one pipe");{char c;read(p[0],&c,1);}all("o",po);ms(5);write(p[1],"x",1);end("poll on one pipe");
 DONE();}
