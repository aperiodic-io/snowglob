// How this process stops and hands over to our kernel, and what its threads may still ask of the host. See src/enter.rs.
__attribute__((visibility("hidden"))) void restorer(void);
asm("restorer: mov $15,%eax\n syscall\n");
// `n` counts this lane's stops: the host may make the call again, and our kernel must see that it is the same one.
__attribute__((visibility("hidden"))) void stop(long,long,long n);
asm("stop: mov $" STR(NR_STOP) ",%eax\n syscall\n ret\n");
#define LD(f) BPF_STMT(BPF_LD|BPF_W|BPF_ABS,offsetof(struct seccomp_data,f))
#define EQ(k,t) BPF_JUMP(BPF_JMP|BPF_JEQ|BPF_K,k,t,0)
#define RET(k) BPF_STMT(BPF_RET|BPF_K,k)
static int install(struct sock_filter*f,int n,int flags){struct sock_fprog p={n,f};return sc(__NR_seccomp,SECCOMP_SET_MODE_FILTER,flags,&p,0);}
static int listener(int a,int b){struct sock_filter f[]={LD(nr),EQ(a,2),EQ(b,1),RET(SECCOMP_RET_ALLOW),RET(SECCOMP_RET_USER_NOTIF)};return install(f,5,SECCOMP_FILTER_FLAG_NEW_LISTENER);}
// The last thing before the guest runs.
static inline void lock_guest(void){
  // The guest has calls with these numbers of its own, which are for our kernel: only two instructions are for the host.
  unsigned long back=(unsigned long)restorer+7,halt=(unsigned long)stop+7;
  struct sock_filter f[]={LD(arch),EQ(AUDIT_ARCH_X86_64,1),RET(SECCOMP_RET_TRAP),LD(nr),EQ(NR_STOP,2),EQ(__NR_rt_sigreturn,3),RET(SECCOMP_RET_TRAP),
    LD(instruction_pointer),BPF_JUMP(BPF_JMP|BPF_JEQ|BPF_K,(unsigned)halt,3,2),LD(instruction_pointer),BPF_JUMP(BPF_JMP|BPF_JEQ|BPF_K,(unsigned)back,1,0),RET(SECCOMP_RET_TRAP),
    BPF_STMT(BPF_LD|BPF_W|BPF_ABS,offsetof(struct seccomp_data,instruction_pointer)+4),BPF_JUMP(BPF_JMP|BPF_JEQ|BPF_K,back>>32,1,0),RET(SECCOMP_RET_TRAP),RET(SECCOMP_RET_ALLOW)};
  if(install(f,16,0))DIE(15);
}
