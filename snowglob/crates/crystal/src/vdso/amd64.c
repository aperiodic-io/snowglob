// The page through which amd64 programs read the clock without a system call. The kernel process writes, before it lets the guest run,
// the cycle counter and the guest's monotonic time at that moment to the control page of the confined process. The guest may overwrite
// that page: it then has a wrong clock, nothing else. The kernel never reads these words.
#define CTL ((volatile const unsigned long*)(0x710000000000+256))   // cycles, time in ns, ns per cycle << 32, mode; then the CPUs
// The page that all processes of the machine share (mm.rs CLOCK_VA): the most that any of them read, and whether one of them ran on a CPU
// that was not measured. Any of them may write it: see `most`; the other word can only make all of them read through the most.
#define LAST ((unsigned long*)0x6fffffffc000)
#define SEEN ((volatile unsigned long*)0x6fffffffc008)
#define AHEAD 1000000ul
#define CPUS 384
#define VVAR ((const unsigned long*)(__ehdr_start-4096))   // realtime minus monotonic, and whether this process has LAST
struct ts{long s,n;};struct tv{long s,u;};
extern const char __ehdr_start[] __attribute__((visibility("hidden")));
static inline long fall(long nr,long a,long b){long r;asm volatile("syscall":"=a"(r):"a"(nr),"D"(a),"S"(b):"rcx","r11","memory");return r;}
// The kernel writes these words again at each start of the machine. A thread that is stopped between reading the counter and them would add
// the old one to the new ones: its clock would go back, or be far off if the machine goes on in another process or host. So all of them
// are read together, and again if they have changed.
// The mode (watchdog.rs `mode`): 0, the counter as it is; 1, rdtscp, and on a CPU that was not measured the kernel's clock; 2, the same,
// less the CPU's offset, through the most that a process of the machine read, for CPUs whose counters differ; 3, the kernel's always.
// One read: the shared word, then the clock, of the counter or the kernel's. With the word read first, a value that the processes read
// was not ahead of the clock by more than the CPUs' counters differ, so one that is more than AHEAD ahead was written by somebody else
// and counts for nothing. A word read after the clock may be ahead by as long as this thread was stopped in between, and be right: so
// when the word has changed under us, all is read again, in the same order.
// The CPU's bit and offset are read inside the loop, after the mode and before the mode is read again. The kernel writes the mode and
// the offset before the bit (native.rs `Go::load`): a new bit seen with a mode that has changed since is read again, never taken with the
// old mode, which would take the counter as it is and the clock would go back once the new mode is seen. amd64 keeps these loads in order.
static inline unsigned long once(unsigned long*l,unsigned long*m){
  unsigned lo,hi,aux=0,c,bit;unsigned long b,z,r,o;*l=VVAR[1]?__atomic_load_n(LAST,__ATOMIC_ACQUIRE):0;
  do{b=CTL[0];z=CTL[1];r=CTL[2];*m=CTL[3];
    if(*m)asm volatile("rdtscp":"=a"(lo),"=d"(hi),"=c"(aux)::"memory");else asm volatile("lfence\n rdtsc":"=a"(lo),"=d"(hi)::"memory");
    c=aux&0xfff;bit=*m&&c<CPUS?CTL[32+c/64]>>(c%64)&1:0;o=bit?CTL[96+c]:0;
  }while(z!=CTL[1]||b!=CTL[0]||r!=CTL[2]||*m!=CTL[3]);
  unsigned long t=((unsigned long)hi<<32|lo)-(*m&&c<56?CTL[40+c]:0);   // less what tests say (PK_SKEW), else 0
  // Once a thread of the machine ran on a CPU that was not measured, its kernel's clock (which counts the work of calls too) and the
  // counters of the others all go through the most, in all its processes at once.
  if(*m==1&&VVAR[1]&&*SEEN)*m=2;
  if(*m>=3||(*m&&!bit)){
    if(*m<3&&VVAR[1]){*SEEN=1;*m=2;}
    struct ts k;fall(228,1,(long)&k);return k.s*1000000000ul+k.n;}
  if(*m==2)t-=o;
  return z+(unsigned long)((unsigned __int128)(t-b)*r>>32);
}
static inline unsigned long mono(void){
  for(;;){unsigned long l,m,n=once(&l,&m);
    if(m!=2||!VVAR[1]||(l>n&&l-n>=AHEAD))return n;
    if(l>=n)return l;
    if(__atomic_compare_exchange_n(LAST,&l,n,0,__ATOMIC_ACQ_REL,__ATOMIC_ACQUIRE))return n;}
}
int __vdso_clock_gettime(int id,struct ts*t){
  unsigned long n;
  if(id==1||id==4||id==6||id==7)n=mono();else if(id==0||id==5)n=mono()+VVAR[0];else return fall(228,id,(long)t);
  t->s=n/1000000000;t->n=n%1000000000;return 0;
}
int __vdso_gettimeofday(struct tv*t,void*z){if(z)return fall(96,(long)t,(long)z);if(t){unsigned long n=mono()+VVAR[0];t->s=n/1000000000;t->u=n%1000000000/1000;}return 0;}
long __vdso_time(long*t){long s=(mono()+VVAR[0])/1000000000;if(t)*t=s;return s;}
