// priority inheritance and robust mutexes, whose owner runs on another CPU or is killed there
#include "own.h"
struct sh{pthread_mutex_t m;pthread_cond_t c;long n,own;_Atomic int go;};
static void mk(pthread_mutex_t*m,int pi,int rob){pthread_mutexattr_t a;pthread_mutexattr_init(&a);pthread_mutexattr_setpshared(&a,1);if(pi)pthread_mutexattr_setprotocol(&a,PTHREAD_PRIO_INHERIT);if(rob)pthread_mutexattr_setrobust(&a,PTHREAD_MUTEX_ROBUST);int r=pthread_mutex_init(m,&a);if(r){CHECK(r==0,"pthread_mutex_init(pi %d robust %d): %d",pi,rob,r);}}
static struct sh*s;static void*adder(void*a){for(int i=0;i<5000;i++){pthread_mutex_lock(&s->m);long v=s->n;s->n=v+1;pthread_mutex_unlock(&s->m);}return 0;}
int main(){for(int pi=0;pi<2;pi++){s=shm_(4096);
  pthread_mutex_t t;pthread_mutexattr_t a;pthread_mutexattr_init(&a);if(pi)pthread_mutexattr_setprotocol(&a,PTHREAD_PRIO_INHERIT);int r=pthread_mutex_init(&t,&a);CHECK(r==0,"pi %d: init %d",pi,r);if(r)continue;
  mk(&s->m,pi,0);s->n=0;pthread_t th[4];for(int i=0;i<4;i++)th[i]=go(adder,0);for(int i=0;i<4;i++)pthread_join(th[i],0);CHECK(s->n==20000,"pi %d: 4 threads count to %ld of 20000",pi,s->n);
  s->n=0;for(int i=0;i<4;i++)if(!fork()){adder(0);_exit(0);}while(wait(0)>0);CHECK(s->n==20000,"pi %d: 4 processes %ld",pi,s->n);
  {struct timespec e;pthread_mutex_lock(&s->m);if(!fork()){clock_gettime(CLOCK_REALTIME,&e);e.tv_nsec+=50000000;if(e.tv_nsec>=1000000000)e.tv_nsec-=1000000000,e.tv_sec++;double z=now();int r=pthread_mutex_timedlock(&s->m,&e);_exit(r==ETIMEDOUT&&now()-z>.03?0:r+1);}int w=0;wait(&w);CHECK(w==0,"pi %d: timed lock ends in time: %x",pi,w);pthread_mutex_unlock(&s->m);}
  // robust: the owner is killed while it runs on another CPU and others wait
  mk(&s->m,pi,1);int bad=0,dead=0;for(int k=0;k<300;k++){s->go=0;pid_t o=fork();if(!o){int r=pthread_mutex_lock(&s->m);if(r==EOWNERDEAD)pthread_mutex_consistent(&s->m);s->own=1;s->go=1;for(;;)s->n++;}while(!s->go)sched_yield();
   pid_t w=fork();if(!w){alarm(5);int r=pthread_mutex_lock(&s->m);if(r==EOWNERDEAD){long v=s->n;for(volatile int i=0;i<30000;i++);if(v!=s->n)_exit(3);pthread_mutex_consistent(&s->m);pthread_mutex_unlock(&s->m);_exit(9);}_exit(r?1:2);}if(k%2)ms(.2);kill(o,SIGKILL);reap(o);int st=reap(w);if(WIFEXITED(st)&&WEXITSTATUS(st)==9)dead++;else bad++;}
  CHECK(!bad,"pi %d: owner killed 300 times, the waiter learned of it %d times and the owner wrote no more",pi,dead);
  // robust list of a thread that ends
  pthread_mutex_t rm;mk(&rm,pi,1);s->go=0;void*lk(void*x){pthread_mutex_lock(x);return 0;}pthread_t q=go(lk,&rm);pthread_join(q,0);r=pthread_mutex_lock(&rm);CHECK(r==EOWNERDEAD,"pi %d: thread that ended with the lock: %d",pi,r);}
 {_Atomic int f=0;long r=futex(&f,FUTEX_UNLOCK_PI,0,0,0,0);CHECK(r==-1&&errno==EPERM,"unlock of a lock that is not ours: %ld %d",r,errno);r=futex(&f,FUTEX_LOCK_PI,0,0,0,0);CHECK(r==0&&f==gettid(),"lock: %ld %x",r,f);r=futex(&f,FUTEX_LOCK_PI,0,0,0,0);CHECK(r==-1&&errno==EDEADLK,"again: %ld %d",r,errno);r=futex(&f,FUTEX_UNLOCK_PI,0,0,0,0);CHECK(r==0&&f==0);f=999999;r=futex(&f,FUTEX_TRYLOCK_PI,0,0,0,0);CHECK(r==-1&&errno==ESRCH,"owner does not exist: %ld %d",r,errno);}
 DONE();}
