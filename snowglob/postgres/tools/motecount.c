// motecount: a qemu-user (>= 9.2) TCG plugin that measures what a software machine pays for.
//
//   QEMU_PLUGIN="/opt/qemu/motecount.so,out=/dev/shm/mc,marks=/opt/qemu/marks"
//
// Every guest process that maps the same `out` file (forks included) adds to it:
//   * instructions retired, per process                              (slots)
//   * first touch per epoch of each 4 KiB page: read, write, execute (events)
//     including pages the kernel fills for read/pread/readv/recvfrom
//   * every syscall with its arguments and result                    (events)
//   * entry of the functions listed in `marks` ("hex-vaddr name")    (events)
//   * instructions per translation block                             (prof)
// A controller (mc.py) advances `epoch` while the guest is idle, so work is attributed to a phase.
#define _GNU_SOURCE
#include <fcntl.h>
#include <glib.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>
#include <qemu-plugin.h>

QEMU_PLUGIN_EXPORT int qemu_plugin_version = QEMU_PLUGIN_VERSION;

#define SLOTS 8192
#define PROF (1u << 20)
#define EVENTS (6u << 20)
enum { EV_READ = 1, EV_WRITE, EV_EXEC, EV_SYS, EV_RET, EV_MARK, EV_FORK, EV_START, EV_EXE };

typedef struct { _Atomic uint32_t pid; uint32_t ppid; _Atomic uint64_t insns, _r0, _r1, syscalls; } Slot;
typedef struct { uint32_t type, slot; uint64_t icount, a, b, c, d; uint32_t epoch, x; } Event;
typedef struct { _Atomic uint64_t key; uint64_t pc; uint32_t slot, epoch; _Atomic uint64_t insns; } Prof;
typedef struct {
    _Atomic uint64_t epoch, nslots, nevents, flags; // flags: 1 pages, 2 syscalls, 4 profile
    uint64_t load_base, _pad[3];
    Slot slots[SLOTS];
    Prof prof[PROF];
    Event ev[EVENTS];
} Shared;

static Shared *sh;
static Slot *me;
static uint32_t me_i;
static uint64_t forkgen;
static bool is_pg;
static uint64_t base;

static void new_slot(uint32_t type) {
    uint32_t parent = me ? me_i : 0;
    me_i = atomic_fetch_add(&sh->nslots, 1) % SLOTS;
    me = &sh->slots[me_i];
    me->ppid = getppid();
    me->insns = me->syscalls = 0;
    me->pid = getpid();
    uint64_t n = atomic_fetch_add(&sh->nevents, 1);
    if (n < EVENTS) sh->ev[n] = (Event){ type, me_i, 0, parent, 0, 0, 0, (uint32_t)sh->epoch, 0 };
}
static void emitx(uint32_t type, uint64_t a, uint64_t b, uint64_t c, uint64_t d, uint32_t x) {
    uint64_t n = atomic_fetch_add(&sh->nevents, 1);
    if (n < EVENTS) sh->ev[n] = (Event){ type, me_i, me->insns, a, b, c, d, (uint32_t)sh->epoch, x };
}
#define emit(t, a, b, c, d) emitx(t, a, b, c, d, 0)

// Private table: page -> stamp of the last epoch in which it was read / written / executed.
#define PT (1u << 17)
static struct { uint64_t page, stamp[3]; } *pt;
static inline void touch(uint64_t va, int kind) {
    if (!(sh->flags & 1)) return;
    static __thread uint64_t last[3], last_stamp;
    uint64_t page = va >> 12, stamp = (sh->epoch << 16) + forkgen + 1;
    if (last_stamp == stamp && last[kind] == page) return;
    if (last_stamp != stamp) { last_stamp = stamp; last[0] = last[1] = last[2] = 0; }
    last[kind] = page;
    uint32_t i = (page * 0x9E3779B97F4A7C15ull) >> 47;
    while (pt[i].page != page && pt[i].page) i = (i + 1) & (PT - 1);
    pt[i].page = page;
    if (pt[i].stamp[kind] != stamp) { pt[i].stamp[kind] = stamp; emit(EV_READ + kind, page, 0, 0, 0); }
}

static void on_mem(unsigned v, qemu_plugin_meminfo_t info, uint64_t va, void *u) {
    touch(va, qemu_plugin_mem_is_store(info) ? 1 : 0);
}
static void on_tb(unsigned v, void *u) {
    uint64_t pc = (uint64_t)u & ((1ull << 48) - 1), n = (uint64_t)u >> 48;
    atomic_fetch_add_explicit(&me->insns, n, memory_order_relaxed);
    touch(pc, 2);
    if (sh->flags & 4) {
        uint32_t e = sh->epoch;
        uint64_t key = pc ^ ((uint64_t)me_i << 48) ^ ((uint64_t)e << 40);
        key = key ? key : 1;
        uint32_t i = (key * 0x9E3779B97F4A7C15ull) >> 44;
        for (int k = 0; k < 64; k++, i = (i + 1) & (PROF - 1)) {
            uint64_t old = sh->prof[i].key;
            if (!old && atomic_compare_exchange_strong(&sh->prof[i].key, &old, key)) {
                sh->prof[i].pc = pc; sh->prof[i].slot = me_i; sh->prof[i].epoch = e; old = key;
            }
            if (old == key) { atomic_fetch_add_explicit(&sh->prof[i].insns, n, memory_order_relaxed); break; }
        }
    }
}
static void on_mark(unsigned v, void *u) { emit(EV_MARK, (uint64_t)u, 0, 0, 0); }

static GHashTable *marks;
static char *marks_file;
static void load_marks(void) { // the binary is not known yet when the plugin is installed
    const char *path = qemu_plugin_path_to_binary();
    char nm[33] = { 0 };
    if (path) { const char *b = strrchr(path, '/'); strncpy(nm, b ? b + 1 : path, 32); }
    uint64_t w[4]; memcpy(w, nm, 32);
    emit(EV_EXE, w[0], w[1], w[2], w[3]);
    is_pg = path && g_str_has_suffix(path, "/postgres");
    if (is_pg && marks_file) {
        FILE *f = fopen(marks_file, "r");
        unsigned long va; char name[128];
        marks = g_hash_table_new(g_direct_hash, g_direct_equal);
        // Offsets are relative to the first executable segment, which qemu reports as start_code.
        for (uintptr_t i = 1; f && fscanf(f, "%lx %127s", &va, name) == 2; i++) g_hash_table_insert(marks, (void *)va, (void *)i);
        if (f) fclose(f);
    }
}
static void on_trans(qemu_plugin_id_t id, struct qemu_plugin_tb *tb) {
    size_t n = qemu_plugin_tb_n_insns(tb);
    uint64_t pc = qemu_plugin_tb_vaddr(tb);
    static bool loaded;
    if (!loaded) { loaded = true; load_marks(); }
    qemu_plugin_register_vcpu_tb_exec_cb(tb, on_tb, QEMU_PLUGIN_CB_NO_REGS, (void *)(pc | (uint64_t)n << 48));
    for (size_t i = 0; i < n; i++) {
        struct qemu_plugin_insn *in = qemu_plugin_tb_get_insn(tb, i);
        qemu_plugin_register_vcpu_mem_cb(in, on_mem, QEMU_PLUGIN_CB_NO_REGS, QEMU_PLUGIN_MEM_RW, NULL);
        if (marks) {
            if (!base) base = sh->load_base = qemu_plugin_start_code();
            gpointer m = g_hash_table_lookup(marks, (void *)(qemu_plugin_insn_vaddr(in) - base));
            if (m) qemu_plugin_register_vcpu_insn_exec_cb(in, on_mark, QEMU_PLUGIN_CB_NO_REGS, m);
        }
    }
}

static __thread uint64_t args[4];
static void on_sys(qemu_plugin_id_t id, unsigned v, int64_t num, uint64_t a1, uint64_t a2, uint64_t a3,
                   uint64_t a4, uint64_t a5, uint64_t a6, uint64_t a7, uint64_t a8) {
    args[0] = a1; args[1] = a2; args[2] = a3; args[3] = a4;
    me->syscalls++;
    if (sh->flags & 2) emitx(EV_SYS, num, a1, a2, a3, (uint32_t)a4);
}
static void fill(uint64_t p, int64_t n) { for (uint64_t q = p & ~0xfffull; n > 0 && q < p + n; q += 4096) touch(q, 1); }
static void on_ret(qemu_plugin_id_t id, unsigned v, int64_t num, int64_t ret) {
    if (sh->flags & 2) emit(EV_RET, num, ret, 0, 0);
    if (ret <= 0) return;
    if (num == 63 || num == 67 || num == 207) fill(args[1], ret); // read, pread64, recvfrom
    if (num == 65 || num == 69) { // readv, preadv; guest_base is 0 for a 64-bit guest
        struct { uint64_t p, n; } *io = (void *)args[1];
        for (uint64_t i = 0; i < args[2] && ret > 0; i++) {
            int64_t n = (int64_t)io[i].n < ret ? (int64_t)io[i].n : ret;
            fill(io[i].p, n); ret -= n;
        }
    }
}
static void in_child(void) { forkgen++; new_slot(EV_FORK); }

QEMU_PLUGIN_EXPORT int qemu_plugin_install(qemu_plugin_id_t id, const qemu_info_t *info, int argc, char **argv) {
    const char *out = NULL, *mf = NULL;
    for (int i = 0; i < argc; i++) {
        if (g_str_has_prefix(argv[i], "out=")) out = argv[i] + 4;
        if (g_str_has_prefix(argv[i], "marks=")) mf = argv[i] + 6;
    }
    int fd = out ? open(out, O_RDWR) : -1;
    if (fd < 0) { fprintf(stderr, "motecount: create the out= file with mc.py first\n"); return -1; }
    sh = mmap(NULL, sizeof *sh, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    close(fd);
    pt = mmap(NULL, PT * sizeof *pt, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (sh == MAP_FAILED || pt == MAP_FAILED) return -1;
    marks_file = g_strdup(mf);
    new_slot(EV_START);
    pthread_atfork(NULL, NULL, in_child);
    qemu_plugin_register_vcpu_tb_trans_cb(id, on_trans);
    qemu_plugin_register_vcpu_syscall_cb(id, on_sys);
    qemu_plugin_register_vcpu_syscall_ret_cb(id, on_ret);
    return 0;
}
