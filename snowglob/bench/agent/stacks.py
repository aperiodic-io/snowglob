#!/usr/bin/env python3
"""stacks.py FILE.data [HZ]: CPU seconds of a `cpus.py --perf` recording by reason, from the kernel call stacks. First match wins."""
import collections, subprocess, sys

HZ = int(sys.argv[2]) if len(sys.argv) > 2 else 999
PERF = "/usr/lib/linux-tools/6.8.0-163-generic/perf"
WHY = [  # in the host's kernel: (reason, a function somewhere in the stack)
    ("idle", ("cpu_startup_entry", "do_idle", "default_idle", "pv_native_safe_halt")),
    ("interrupts that hit this program", ("sysvec_", "common_interrupt", "asm_sysvec")),
    ("stop: hand over to the helper and back", ("seccomp", "__seccomp_filter")),
    ("signal to our stub (page fault or trap reported)", ("get_signal", "arch_do_signal_or_restart", "rt_sigreturn", "setup_rt_frame", "force_sig")),
    ("page fault handled by the host", ("exc_page_fault", "asm_exc_page_fault")),
    ("mmap, munmap, mprotect, madvise", ("do_mmap", "ksys_mmap", "vm_mmap", "munmap", "mprotect", "madvise", "mremap")),
    ("futex", ("futex",)),
    ("exec, fork, exit", ("execve", "clone", "do_exit", "exit_mmap", "do_fork", "wait4")),
]
by, sub = collections.Counter(), collections.defaultdict(collections.Counter)


def add(comm, frames):
    if not frames:
        return
    top, dso = frames[0]
    if "kernel" not in dso and "]" not in dso:
        by["user code: " + ("helper" if comm.startswith("bk-") or comm == "cpu" else "programs"), ""] += 1
        if comm.startswith("bk-") or comm == "cpu":
            sub["helper"][top] += 1
        return
    names = [f for f, _ in frames]
    why = next((w for w, keys in WHY if any(k in n for n in names for k in keys)), "other")
    by[("host kernel for the helper" if comm.startswith("bk-") or comm == "cpu" else "host kernel for programs") if why != "idle" else "idle", why] += 1
    if why == "other":
        sub["other"][" < ".join(names[-4:])] += 1


comm, frames = "", []
for l in subprocess.Popen([PERF, "script", "-i", sys.argv[1], "-F", "comm,ip,sym,dso"], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True).stdout:
    if not l.strip():
        add(comm, frames)
        frames = []
    elif not l[0].isspace() or not frames and "(" not in l:
        comm = l.strip()
    else:
        p = l.split(None, 1)[1].rsplit("(", 1)
        frames.append((p[0].strip(), p[-1].rstrip(")\n")))
for (a, b), n in sorted(by.items(), key=lambda x: (x[0][0], -x[1])):
    print(f"{n / HZ:7.2f} s  {a}{': ' + b if b else ''}")
for k, c in sub.items():
    print(f"-- {k}: " + "; ".join(f"{n / HZ:.2f} {f[:90]}" for f, n in c.most_common(10)))
