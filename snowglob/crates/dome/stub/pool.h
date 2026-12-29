// Small mmap and munmap answered without our kernel. The pool is ordinary private memory of the guest: our kernel sees one
// mapping, clones and stores its pages like any other, and only says when every page of it is mapped writable here (k->pool).
// Its first page keeps the books, so they are part of the guest's state too. Nothing here is trusted by our kernel: a guest that
// spoils its books harms its own memory, as it could anyway.
//
// Several lanes work in it at once, and our kernel may take it away at any moment (another lane forks, or maps over it):
// * No lock: a fork would copy it locked. Pages are claimed with one compare-and-swap; a page claimed belongs to one lane.
// * A page may turn read-only or vanish under us. The fault ends the attempt (see `handler`) and our kernel answers the call.
//   Pages claimed until then are lost until the pool is dissolved.
// * To dissolve it our kernel says so in OPEN, claims every page in one step, and keeps exactly those that were claimed before.
//   A lane learns its `pool` only when it starts, so it looks at OPEN before, and again once it has claimed: only if nothing changed
//   was the claim in time. It can't be said in the books: they are the guest's memory, and advice over a wide range makes them zero,
//   which looks like a new pool.
//   What stays: a lane that the host stops between the first look and the claim, while others unmap the books, put something else
//   there and write to it, changes a word of that. No address of the books is ever told, so this takes calls on others' memory.
// One difference to Linux: memory given back can still be read until it is given out again (zeroed) or the pool is dissolved.
struct books{unsigned long used[POOL_PAGES/64];unsigned char len[POOL_PAGES],dirty[POOL_PAGES];};
#define OPEN __atomic_load_n((unsigned long*)(CMD_VA+POOL_OPEN),__ATOMIC_SEQ_CST)
static int pool_call(greg_t*r,unsigned long pool){
  struct books*b=(void*)pool;unsigned long n=((unsigned long)r[REG_RSI]+4095)>>12;
  unsigned long open=OPEN;
  if((open&~4095ul)!=pool)return 0;
  if(r[REG_RAX]==__NR_mmap){
    if(r[REG_RDI]||n-1>=POOL_MOST||r[REG_RDX]!=3||r[REG_R10]!=(MAP_PRIVATE|MAP_ANONYMOUS))return 0;
    for(unsigned w=0;w<POOL_PAGES/64;w++){
      unsigned long x=__atomic_load_n(&b->used[w],__ATOMIC_RELAXED);
      for(;;){
        unsigned long f=~(x|!w),m=f;for(unsigned k=1;k<n;k++)m&=f>>k;   // where n free pages begin
        if(!m)break;
        unsigned i=__builtin_ctzl(m);
        if(!__atomic_compare_exchange_n(&b->used[w],&x,x|((1ul<<n)-1)<<i,0,__ATOMIC_ACQ_REL,__ATOMIC_RELAXED))continue;
        // Too late: whatever these books are now, our kernel answers. If it was in time after all, the pages stay taken.
        if(OPEN!=open)return 0;
        unsigned s=w*64+i;
        for(unsigned j=s;j<s+n;j++){if(b->dirty[j])memset((void*)(pool+j*4096ul),0,4096);b->dirty[j]=1;}
        __atomic_store_n(&b->len[s],n,__ATOMIC_RELEASE);r[REG_RAX]=pool+s*4096ul;return 1;
      }
    }
    return 0;
  }
  if(r[REG_RAX]!=__NR_munmap)return 0;
  unsigned long at=r[REG_RDI]-pool,s=at>>12;unsigned char l=n;
  if(at&4095||s-1>=POOL_PAGES-1||n-1>=POOL_MOST||!__atomic_compare_exchange_n(&b->len[s],&l,0,0,__ATOMIC_ACQ_REL,__ATOMIC_RELAXED))return 0;
  // Our kernel has kept the page, or will: then it is the one to unmap it.
  if(OPEN!=open)return 0;
  __atomic_and_fetch(&b->used[s/64],~(((1ul<<n)-1)<<(s%64)),__ATOMIC_RELEASE);
  r[REG_RAX]=0;return 1;
}
