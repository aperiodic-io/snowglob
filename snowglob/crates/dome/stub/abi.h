#pragma once
#define STR2(x) #x
#define STR(x) STR2(x)
// Guest memory ends here, as in src/lib.rs, and our own code begins.
#define VA_LIMIT 0x700000000000
#define CTL_VA 0x710000000000
#define CTL_SIZE 0x8000
// Confined processes at a time, at most.
#define PLACES 16384
// Room for the control pages of this many lanes (threads that run guest code) per process.
#define LANES 8
#define CMD_VA 0x720000000000
#define CMD_SIZE 0x10000
// Numbers that containers allow (getppid, getpgrp, getuid): if an outer filter answers with an error, that wins over our
// notification. Ours never let them reach the host.
#define NR_STOP 110
#define NR_HELP 111
#define NR_FAIL 102
#define POOL_PAGES 128
#define POOL_MOST 16
// In the head of the page of commands, which only our kernel writes: the pool that is open now, its address, and in the lower 12
// bits how many there were in this process. No address: none (pool.h).
#define POOL_OPEN 8
#ifndef __ASSEMBLER__
struct ctl{unsigned long sig,code,uc,addr,fs,gs,fsgsbase,pid,helper_ready,no_tsc,no_cpuid,tid,pool,served,in_pool,call,call_code,stops;};
#endif
