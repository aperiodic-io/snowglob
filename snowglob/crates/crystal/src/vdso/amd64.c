// The page through which amd64 programs read the clock without a system call. The kernel process writes, before it lets the guest run,
// the cycle counter and the guest's monotonic time at that moment to the control page of the confined process. The guest may overwrite
// that page: it then has a wrong clock, nothing else. The kernel never reads these words.
#define CTL ((volatile const unsigned long*)(0x710000000000+256))   // cycles, time in ns, ns per cycle << 32, run, last
// Where the cycle counters of the CPUs differ, a thread could read less than another one read just before. Then the kernel process writes
// a run number other than 0, and every read returns at least the most that any thread of the machine read in this run.
#define LAST ((unsigned long*)(0x710000000000+256+32))
struct ts{long s,n;};struct tv{long s,u;};
extern const char __ehdr_start[] __attribute__((visibility("hidden")));
static inline long fall(long nr,long a,long b){long r;asm volatile("syscall":"=a"(r):"a"(nr),"D"(a),"S"(b):"rcx","r11","memory");return r;}
// The kernel writes these words again at each start of the machine. A thread that is stopped between reading the counter and them would add
// the old one to the new ones: its clock would go back, or be far off if the machine goes on in another process or host. So all of them
// are read together, and again if they have changed.
static inline unsigned long mono(void){
  unsigned lo,hi;unsigned long b,z,r;
  do{b=CTL[0];z=CTL[1];r=CTL[2];asm volatile("lfence\n rdtsc":"=a"(lo),"=d"(hi)::"memory");}while(z!=CTL[1]||b!=CTL[0]||r!=CTL[2]);
  unsigned long t=(unsigned long)hi<<32|lo,n=z+(unsigned long)((unsigned __int128)(t-b)*r>>32);
  if(CTL[3]){unsigned long l=__atomic_load_n(LAST,__ATOMIC_ACQUIRE);
    while(n>l&&!__atomic_compare_exchange_n(LAST,&l,n,1,__ATOMIC_ACQ_REL,__ATOMIC_ACQUIRE));
    if(n<l)n=l;}
  return n;
}
static inline unsigned long wall(void){return mono()+*(const unsigned long*)(__ehdr_start-4096);}   // realtime minus monotonic, from the kernel
int __vdso_clock_gettime(int id,struct ts*t){
  unsigned long n;
  if(id==1||id==4||id==6||id==7)n=mono();else if(id==0||id==5)n=wall();else return fall(228,id,(long)t);
  t->s=n/1000000000;t->n=n%1000000000;return 0;
}
int __vdso_gettimeofday(struct tv*t,void*z){if(z)return fall(96,(long)t,(long)z);if(t){unsigned long n=wall();t->s=n/1000000000;t->u=n%1000000000/1000;}return 0;}
long __vdso_time(long*t){long s=wall()/1000000000;if(t)*t=s;return s;}
