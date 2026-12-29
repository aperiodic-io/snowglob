# Chromium up and running, as fast as possible

Status: 2026-12-24, fourth version: Chromium with its own sandbox on the common base, measured beside Linux and Docker (section 3b). Programs and raw output: `mote/arch/chromium` (throwaway). Times are p50 unless stated.
**M** = measured here. **C** = calculated or estimated. **V** = claimed by a vendor or project. Host: 4 vCPUs, itself a VM, Linux 6.18, no KVM.

## The answer

**Today, on the common base, four CPUs, Chromium's own sandbox on (M, section 3b). This replaces the older figures below, which come from the prototype with one CPU and without that sandbox:**

* **A ready browser of one's own answers after 13 ms** and shows a **new page after 101 ms**, at **7 to 9 MB** each. On Linux a new browser needs 136 ms and 47 to 62 MB, in Docker 254 ms and 65 to 80 MB. The targets of 10 and 80 ms are missed narrowly.
* **Going back to a loaded page takes 52 ms against about 505.** A whole agent session with one return is level with Linux; more returns win.
* **Where we lose:** a browser started from nothing is twice as slow as on Linux (274 against 136 ms, about as Docker), a heavy page takes 1.7x, Speedometer reaches 0.77 of Linux (0.66 before the last patch).

1. **Chromium runs on mote's own kernel, and can be forked while it runs.** Headless shell 159 on the native prototype (candidate B), no KVM: DevTools answers, a page with script loads, the picture is
   right. A fork of the running browser with its loaded page (12 processes, 122 threads) gives its **first answer after 4.5 to 7.5 ms, p99 7 to 12** (M, p50 of six runs), a **screenshot after 40 to 52 ms**, and holds
   about 2 MB of its own plus 1.5 MB of page tables. Copying a running browser is not new (gVisor restores one in 99 ms, M; NVIDIA's TimeTravelContainer forks one). I found nobody who does it in under 10 ms without KVM.
2. **The first new page in a fork takes 119 to 128 ms.** The target of 80 is missed. A new native browser needs 112 to 162. So today the gain is large if the page is already loaded in the template, and small if not.
3. **Speed once running, against plain Linux.** On one CPU opening a tab costs about 1.2x (103 against 86 ms, medians of three runs that differ a lot). But the prototype can use only one CPU, and native Chromium on
   four needs 49 ms. So the real distance is about 2x, and **parallel guest threads are the next thing to win**.
   **On a heavy page it is worse:** 13 MB of scripts, fonts and WebAssembly load in 1.55 to 1.7x the time of Linux on the same single CPU, and about 2.3x Linux on four. gVisor needs 2.1x and 2.6x.
4. **I was wrong about the main danger.** It is not messages. I made real Chromium pay extra for each thing in turn: calls 2.6 us dearer cost 0 to 8 %, wake-ups 5 us dearer 2 %, page faults 20 us dearer
   **1.9x to 2.9x**, one CPU instead of four 1.8x. Faults and one CPU together give 4.1x, about gVisor's figure. So kernel state in shared memory (idea 2) is **dropped**.
5. **For an agent, going back is the gain.** Browser and Playwright are both part of the machine, so a checkpoint takes no measurable time, and returning to a loaded, filled-in page takes **57 ms, against 789 on Linux with four CPUs** (new page, same steps again) and 1,635 on gVisor (M, medians of three).
   Four branches at once take 1.3 s on our one CPU, as long as Linux needs on four. The whole session is still slower than Linux on four CPUs (5.0 against 3.7 s), because of its two plain page loads.
6. **Unmodified Playwright works**, from outside against forks and from inside the machine: connect, context, page, type, click, screenshot, with right results and pictures.
7. **Copies no longer share random numbers, and Chromium needs no patch for it.** Keys and TLS greetings are fresh in every fork. `Math.random()` is too, in pages, frames, workers and tabs. But this rests on one refusal by our kernel: if it said yes
   to `MADV_WIPEONFORK` without doing it, **all forks would send the same TLS keys** on a CPU without hardware randomness (M).
8. **Chromium runs with its own sandbox on our kernel** (M), on the common base with my two patches: no `--no-sandbox`, as an ordinary user. A new browser starts 15 to 50 ms later, pages and forks take as long as without. The same work makes `bwrap --unshare-all` run (section 4). The figures above are from before, **without** that sandbox. On the way I found that **our kernel, the product's too, already promises three protections it does not give**: `capset`, dropping from the bounding set, and "not dumpable" answer yes and do nothing (M). The fix for these three is in the product since 3a3feb7 (section 4).

**Proposed line for the needs table**

| | Need | Target | Today |
|---|---|---|---|
| N10 | Chromium: copy of a running browser answers over DevTools / first small local page / page load once running / memory of an untouched copy | 10 ms / 80 ms / at most 1.3x native / 10 MB | common base with patches, own sandbox, four CPUs: 13 ms / 101, or 36 if the page is in the template / 1.3x (small page) to 1.7x (heavy page) / 7 to 9 MB |

## 1. What was measured

Chromium for Testing 159, headless shell and full, as installed in this container. Chromium ran as an ordinary user with **its own sandbox on**, unless a table says otherwise.
The page is small, local, with styles, script, 200 elements and an image. "First page" ends when the PNG has arrived. This build may differ from upstream.

### Start of a new browser (M)

| ms, p50 / p99 | DevTools answers | page loaded | screenshot | processes | n |
|---|--:|--:|--:|--:|--:|
| headless shell, default flags | 53 / 62 | 116 / 126 | 162 / 172 | 8 | 20 |
| best flags found | 37 / 46 | 97 / 112 | 112 / 133 | 5 | 20 |
| `--single-process` (no sandbox) | 34 / 37 | 94 / 106 | 147 / 149 | 1 | 7 |
| full Chrome, new headless | 198 / 214 | 391 / 429 | 431 / 477 | 15 | 7 |
| headless shell, cold page cache | 234 / 319 | 419 / 512 | 487 / 575 | 8 | 7 |
| best flags, cold page cache | 228 / 257 | 405 / 431 | 424 / 452 | 5 | 7 |
| full Chrome, cold page cache | 611 / 666 | 873 / 938 | 917 / 1,014 | 15 | 7 |

* p99 of 7 or 20 samples is simply the worst one.
* **The largest single gain is not waiting for the next frame**: `--disable-frame-rate-limit --disable-gpu-vsync` saves about 35 ms on the first screenshot. It
  also doubles the system calls of a page load, and I did not test animated pages, which may then burn a whole CPU.
* "Best flags" also turn off D-Bus and background work, start before the sandbox helper has answered (`DeferZygoteHandshake`, possibly only in this build), and run graphics and network
  code inside the browser process. **That last step removes two inner walls of Chromium.** Without it the shell needs 138 to 143 ms.
* `--single-process` gains little and crashed when a second browser context was used. Not usable.
* Loading, relocating and leaving the program takes 12 ms (`--version`), so relocation tricks can save at most that.
* `--jitless` and turning off graphics changed nothing visible at start. (These came from an early run whose web server added 40 ms per connection; only differences count.)

### A page in a browser that already runs (M, n = 12)

| ms to screenshot, p50 / p99 | default flags | fast flags | full Chrome, fast flags |
|---|--:|--:|--:|
| new tab | 96 / 106 | 73 / 88 | 69 / 83 |
| new context and tab | 104 / 131 | 78 / 87 | 138 / 150 |
| navigation in the open tab | 68 / 86 | 44 / 59 | 59 / 72 |

A new context alone costs 1.2 ms. It separates cookies and storage, **not tenants**: all contexts share one browser process.
On a loaded page `Runtime.evaluate` takes 0.6 to 1.2 ms; a screenshot 13 to 22 ms as fast PNG, 22 to 54 as ordinary PNG, 10 to 47 as JPEG (n = 60).

### What our kernel would have to carry (M)

| | shell, DevTools ready | shell, one page | five flags-reduced processes, one page | full Chrome, fast flags, one page |
|---|--:|--:|--:|--:|
| processes / threads | 7 / 50 | 8 / 63 | 5 / 48 | 15 / 158 |
| mappings / descriptors | 2,295 / 148 | 2,802 / 222 | 1,812 / 163 | 9,778 / 604 |
| memory, PSS | 110 MB | 175 MB | 164 MB | 446 MB |
| private and written | 22 MB | 45 MB | 42 MB | 194 MB |
| **shared and writable, resident** | **0.1 MB** | **2.8 MB** | **2.7 MB** | **10 MB** |

* Who shares: after one page 2.6 of the 2.8 MB are between the renderer and the graphics process (pictures and commands). The rest are small rings between the
  browser process and each other process. Everything else that is shared is read-only files.
* Address space: a renderer reserves about 1.4 TB. Never limit address space with `RLIMIT_AS`.
* **System calls:** 8,600 of 94 kinds until DevTools answers, 10,400 more until the first screenshot, with 11,800 and 9,750 page faults. An idle browser makes 2 to 4 a second.
* **Navigation in an open tab:** 2,750 calls and 2,600 page faults with default flags. 75 % are messages and waiting (`epoll_wait`, `sendto`, `recvmsg`, `read`, `write`), 11 % are futexes
  private to one process, 8 % files, 5 % mappings. With fast flags 5,800 calls.
* **Code made at run time:** V8 makes one range of 512 MB writable and executable, with one `mprotect`, and never asks again. No further call reveals new code. So write-xor-execute cannot be
  enforced from outside, and a patcher of `syscall` instructions must not touch this range (TTC corrupted Chromium's compiled code that way, [audit](https://raw.githubusercontent.com/NVlabs/TimeTravelContainer/master/g3doc/proposals/timetravel_ttc_audit.md)).
  This host has no protection keys; with them V8 behaves differently.
* **Beyond Python and Postgres** it needs: `clone` with namespaces and seccomp filters inside the guest (or an explicit replacement), `memfd` shared both ways, descriptors sent over sockets,
  `eventfd`, `epoll`, `inotify`, netlink, `/proc/self` details, thread priorities, `madvise` variants.

### Density (M)

Memory per additional browser with one page, from the system's free memory, 8 browsers: headless shell 70 MB, with the graphics and network process folded in 57 MB, full Chrome 265 MB.
CPU to the first screenshot: 200, 220 and 870 ms. So 15 GB hold about 200 headless browsers with one small page (C); real pages need more.

## 2. Kill tests

| # | Could this kill it? | Measured | Verdict |
|---|---|---|---|
| 1 | One running browser with a new context beats every copy | new context to screenshot 78 ms, new browser 112 to 162 | It wins today, but isolates only by Chromium itself |
| 2 | A live, multi-threaded Chromium cannot be frozen and copied | CRIU: 4 processes, 80 MB image. Copies are back after about 80 ms (5 of 5 after the first), the page's state is intact, and they load new pages, open tabs and start TLS | **Refuted** |
| 3 | The same with Chromium's sandbox on | CRIU refuses: nested PID namespace | CRIU cannot; our kernel would own those namespaces |
| 4 | An existing system without KVM is already fast enough | gVisor, page loaded: answer after 99 ms, screenshot 149 (n = 8, worst 157) | **The bar to beat** |
| 5 | Copying memory and processes is too slow | see below: 4.4 to 5.2 ms | Refuted |
| 6 | Shared memory cannot be copy-on-write between processes, so forks get dear | only 3.3 MB: copied in 1.5 to 1.7 ms, while the processes fork | Refuted for browsers, not for Postgres |
| 7 | A copied tab is slow on its first page | blank tab 70 ms; tab that had drawn another page five times **49 ms** (n = 12, inside CRIU copies) | Freeze a warmed tab |
| 8 | Copies share random numbers | see below | **Confirmed, then solved**: section 3 |
| 9 | Our own system calls make a running browser slow | gVisor against native: new tab 318 / 76 ms, open tab 103 / 47, element-heavy script 2.6 / 1.5 s, many objects 1.20 / 0.47 s, pure arithmetic equal (n = 4, no Chromium sandbox in either). Cause: see below | **Refuted for calls. Confirmed for page faults and for a single CPU** |

**Test 5, the replica.** I recorded the mappings, thread counts and present pages of the real frozen browser, and which pages three jobs touch. `replica.c` rebuilds that in one frozen process per
Chromium process, then forks all of them, copies the shared memory, creates the threads, and touches as many pages (n = 100):

| ms after the request, p50 / p99 | 8 processes | 5 processes |
|---|--:|--:|
| shared memory copied, all processes forked | 1.7 / 3.0 | 1.5 / 2.2 |
| threads created | 3.3 / 5.6 | 2.6 / 5.0 |
| **pages of `Runtime.evaluate` in** (10.5 / 8.8 MB read, 1.2 written) | **5.2 / 8.1** | **4.4 / 15.6** |
| pages of a screenshot in (26 / 22 MB, 2.3 written) | 6.3 / 9.6 | 6.1 / 8.9 |
| pages of a navigation in (64 / 56 MB, 11 written) | 10.4 / 14.8 | 9.0 / 15.1 |
| memory of the copy after `evaluate` / after a navigation | 7.6 / 17.5 MB | 6.6 / 15.3 MB |

What it leaves out: Chromium's own work, thread registers, our kernel's tables (descriptors, sockets, timers), the second wall, and host memory for process structures. Which pages are read is known only per
mapping, so I spread them evenly. Eight or nine of 2,763 mappings clash with the test program and are missing. Waking only the four processes that work saves a further 1 ms.

**Test 8, what copies share** (13 copies of each state):

| | distinct values in 13 copies |
|---|--:|
| `Math.random()` in the open tab | **1** |
| `Math.random()` in that tab **after navigating** | **1** |
| `Math.random()` in a new tab (a new process from Chromium's own zygote) | 13 |
| `crypto.getRandomValues()` | 13 |
| TLS greeting: random, session id, key share | 13 |

So V8's generator is copied and navigation does not renew it. A new tab does, for about 24 ms more (73 against 49 ms). The TLS result holds on this CPU, which has a hardware random generator; BoringSSL's authors
[warn](https://boringssl.googlesource.com/boringssl/+/b1086cdb12052b23b9aa64c9c632fd7a0c6dc467) about cloned machines without one. I did not test keys or tickets of connections open at the freeze: freeze without any.
V8's hash seed is probably shared too (not tested). Copies also needed **the profile folder from the same moment**: with a changed profile the second copy failed.

**Test 9, what makes a page dear.** `inject.c` makes every system call dearer (a seccomp filter that computes), `burn.c` every page fault or wake-up (a BPF program). Fast flags, p50, against native in the same run:

| extra price | open tab | new tab |
|---|--:|--:|
| every call +2.6 us (n = 14) | 1.07x | 1.08x |
| every wake-up +5 us / +20 us (n = 36 and 9) | 1.02x / 1.13x | 0.95x / 1.08x |
| every page fault +2 / +5 / +10 us | 1.20 / 1.38 / 1.74x | 1.17 / 1.40 / 1.91x |
| 2 CPUs / 1 CPU | 1.17x / 1.76x | 1.05x / 1.44x |
| calls +2.6, faults +2, wake-ups +5 on 4 / 2 / 1 CPUs | 1.21 / 1.52 / 2.31x | 1.22 / 1.37 / 1.92x |
| faults +20 us on 4 CPUs / on 1 CPU, memory filled 4 kB at a time (n = 20) | 2.3 to 2.9x / 4.1x | |

* One opened page takes 2,600 faults, 84 % first writes to fresh memory. They lie close together: with 64 kB blocks filled at once 370 would be left, with 256 kB 130 (C, from the traced addresses).
* This host already fills 16 kB at once. With real 4 kB fills it was 2,800 to 4,200 faults. Larger host blocks (64 kB) did not help further, because the host then uses 4 kB wherever a mapping is too small. Our kernel can do better.
* The native prototype pays 17 to 22 us for a fault it must serve itself (its report), the host 1 to 2. So **memory should be mapped in long runs, so that the host serves the faults**.

## 3. Chromium on our own kernel

`mote/arch/chromium/native`: the native prototype with small patches, on a branch since removed; at 0b55bfe unless a table names 927bd28, which `mk.sh` now takes. One command builds and runs it: `native/run.sh OUT`. Our kernel and all guest threads share one CPU, because a message costs 2.6 us on one CPU and 30 between two.
Chromium runs as root of the guest, with `--no-sandbox`, `--disable-gpu` and an unlimited frame rate.

**What was missing**, in the order Chromium hit it:

| Missing | Effect | Now |
|---|---|---|
| last page of a program file cleared only up to its stated size | glibc's loader crashes, even `/bin/true` | fixed; the product's main branch already had it |
| link count of `/proc/PID/task` | Chromium's fork helper stops: it checks that it has one thread | fixed |
| `inotify` | an error message, then goes on | stand-in that never reports a change |
| clock page (vDSO) for amd64 | **12,200 of 14,400 calls per page were clock reads** | built, see below |
| user namespaces, seccomp, `chroot` rules | Chromium refuses to start with its sandbox on | built for the common base, section 4 |
| netlink, `rseq`, `clone3`, Landlock, protection keys | Chromium goes on without | open, harmless so far |

**Clock page.** Before each entry our kernel writes the cycle counter and the guest's time to the process's control page; the clock page adds the cycles since. So it shows our kernel's time, not the host's. A guest that overwrites these words has a wrong clock
and nothing else: our kernel never reads them. With replay switched on the page is not offered, and every clock read is a call again. A read costs 29 ns instead of 3,700; in 300,000 mixed reads time never went backwards. Calls per opened page: 17,000 became 2,000.

**Against plain Linux** (M, p50 in ms, medians of three alternating runs; the same thing varies by up to 1.6x between runs):

| | Linux, 4 CPUs (one run) | Linux, 1 CPU | ours, 1 CPU, with clock page | ours without it |
|---|--:|--:|--:|--:|
| start to DevTools / first screenshot | 57 / 159 | 80 / 286 | 245 / 592 | 208 / 553 |
| open tab, screenshot | 49 | 86 | 103 | 142 |
| new tab, screenshot | 80 | 146 | 192 | 273 |
| 4,000 elements by script | 334 | 294 | 316 | 400 |
| many objects and JSON | 79 | 70 | 111 | 125 |
| arithmetic loop | 44 | 46 | 41 | 45 |

**Forks of the loaded browser** (M, one CPU, 20 to 40 forks alive at once):

| p50 / p99 ms | nothing prepared | learned and spares filled ahead | own memory |
|---|--:|--:|--:|
| browser process answers (`getVersion`) | 4.1 / 226 | 1.6 / 309 | under 1 MB |
| **page answers (`evaluate`)** | 14 / 46 | **4.5 to 7.5 / 7 to 12** | 2 MB |
| screenshot of the loaded page | 51 / 105 | 40 to 52 / 47 to 65 | 8 MB |
| the page opened again in its tab, with screenshot | 178 / 308 | 119 to 128 / 156 to 427 | 21 MB |
| new tab, page, screenshot | 225 / 457 | not measured | 33 MB |

* The bad p99 of `getVersion` is the first sample: it also pays for throwing away the forks of the test before.
* **Where 4.5 ms go** (M, sums per fork): changing mappings 2.0, Chromium's own code 1.0, copying pages it will write 0.9, our fault handling 0.5. Creating threads costs nothing, because a sleeping thread is only a record in our kernel. That is why it is as fast
  as my floor of 5.2 ms, which had to create all processes and threads. Only 2 of 12 processes wake up for the answer.
* **Learning must be exact:** from this job only, and with writing ahead switched off meanwhile. Else forks copy 1,330 pages instead of 616 (6.3 against 4.5 ms, one run each), or 2,870 when learned from a screenshot too (17 ms).
* **The price:** each spare process takes 9 to 11 ms to fill ahead and 0.7 MB of page tables; a fork needs 2 to 4. Freezing takes 0.4 to 1.8 s per template and moves 130,000 to 180,000 pages (0.5 to 0.7 GB, 0.3 of it the program files), shared by all forks.

**Which moment to freeze** (M, nothing prepared):

| | when DevTools answers | with a warm tab and a loaded page |
|---|--:|--:|
| pages laid out / planned mappings | 72,000 / 1,900 | 160,000 / 10,200 |
| browser process answers | 3.4 ms | 4.1 ms |
| a page's first answer | needs a tab first | 14 ms |
| first page with screenshot | 298 ms, 29 MB | 178 ms, 35 MB |

So freeze late: the warm template costs about 0.35 GB more, once, and saves 120 ms per copy.

**What must be renewed in a copy**

| | From outside? | State |
|---|---|---|
| `Math.random()` | **yes** | done, everywhere. V8 keeps each generator's first seed beside its state, so our kernel finds all of them by calculation, without help from a page: 30 generators of processes and workers and 2 of pages, in 5 to 7 s once per template. It overwrites 16 bytes in each. No visible cost per fork. The search depends on V8's source of this version and must be tested with each new one |
| `crypto.getRandomValues()`, TLS | yes | fresh, see below. Freeze without open connections all the same |
| wall clock | yes | our kernel's `set_wall`; not tested with a template that is hours old: timers may all fire at once |
| user agent, time zone, window size | yes, over DevTools | works, but 81 ms to the first answer, because the page is laid out again. Better one template per identity |
| cookies, profile folder | yes | the folder is part of the machine and forks with it |
| V8's hash seed, addresses of memory (ASLR) | no | **the same in all copies** (C). One copy that leaks its addresses tells those of the others. Needs a hook in Chromium, or fresh templates now and then |
| DevTools ids of tabs and sessions | not needed | the same in all copies; the caller must keep copies apart |

**What is fresh in a fork** (`native-fresh.txt`, M, 12 forks each): `Math.random()` and `crypto.getRandomValues()` in the open page, in a frame, a worker and a second tab that existed before the freeze (`crypto` not tried in the frame), and in new ones; and the random part, session id and key share of the first TLS greeting. All 12 different, always.
This is also so with the CPU's random instruction hidden from Chromium. Then I let our kernel say yes to `madvise(MADV_WIPEONFORK)` without wiping when a machine is cloned. **All 12 forks sent the same TLS key share, and every page, worker and tab from before the freeze gave the same `getRandomValues()`.**
BoringSSL uses that page to notice a fork. While we refuse, it asks our kernel for randomness on every call. So: **never accept `MADV_WIPEONFORK` unless cloning a machine wipes those pages too.** On a CPU with the random instruction nobody would notice the mistake.

**Unmodified Playwright** (`pw.cjs`, `heavy.py`, `native/pw.sh`). The heavy page: eight libraries, the TypeScript compiler (9 MB), four web fonts, WebAssembly, 1,500 table rows, a form; all local files. Playwright 1.63 connects over DevTools, makes a context and a page, loads, fills, types, clicks and takes a picture.
All values are right and the pictures inside the machine have the same size as on Linux. Nothing new was missing in our kernel.

| ms, Playwright and Chromium both inside | Linux, 1 CPU | **ours, 1 CPU** | gVisor, 1 CPU | Linux, 4 CPUs | gVisor, 4 CPUs |
|---|--:|--:|--:|--:|--:|
| whole script, first visit | 1,240 to 1,500 | 2,150 to 2,490 | 2,690 | 976 | 2,110 |
| whole script, second visit | 1,110 to 1,340 | 1,660 to 2,250 | 2,260 | 886 | 2,080 |
| loading the heavy page, repeated | 640 to 820 | 1,210 to 1,270 | 1,680 | not measured | not measured |
| loading only the compiler, repeated | 258, 321 | 297, 371 | 505 | | |
| loading only the eight libraries, repeated | 249, 248 | 204, 240 | 422 | | |

* From outside, three forks each did the whole script in 1.75 to 2.06 s, 0.16 of it for connecting. Linux with Chromium on one CPU: 1.17 to 1.64.
* **Single parts are level with Linux, everything together is not. The gap is now accounted for** (`native/balance.py`, `native-balance.txt`). Processor time per load of the heavy page, one CPU, medians of four alternating rounds (M). In brackets five rounds before that:

| ms per load | Linux | ours |
|---|---|---|
| Chromium's own code | 647 (772) | 772 (860) |
| the host's kernel, for the guest | 92 (95) | 180 (197) |
| our kernel | none | 179 (190) |
| *wall time of the load* | *640 (714)* | *941 (989)* |

  * The earlier "100 to 200 ms I cannot explain" was a mistake in my books: our counter for "guest time" also holds the way there and back. Of a round trip of 3.6 us it books 3.3 us as guest time (M), and a load has **22,000 stops**, so over 70 ms (C).
  * It also hid **44,000 page faults per load that the host answers alone** (Linux: 24,000). Filling long writable mappings ahead removes two thirds of them, but **gains nothing**: 941 against 937 ms, eight alternating rounds. A first look had promised 10 %; that was noise. Not adopted.
  * Not the reason: page size (reading memory costs the same from 1 to 64 MB, within 10 %) and speculation limits (none are on).
  * Chromium's own code runs 11 and 19 % slower in the two sets; single rounds overlap. Caches emptied by the stops would explain it (E, not shown).
  * No single call stands out among the 16,400 per load. Those that need nothing from us (`gettid`, `getpid`, `gettimeofday`) are 1,070, about 5 ms. **So only fewer or cheaper stops help**: a cheaper wall, or more CPUs, because about 1,800 stops are waits.
* These are 1 to 3 runs per cell. One early run of the fork test printed nothing before its time limit; eleven repeats were fine. Unexplained.

**The browser session of the agent benchmark** (`native/session.cjs`, `session.py`, prototype at 927bd28). Load the heavy page twice, fill in a word, click, checkpoint; type another word and click; go back and read the page **without loading it again**; then four branches, each with its own word and picture.
Linux and gVisor have no checkpoint in this test: there, going back means a new page and all steps again, and the four branches are four pages at the same time. gVisor can restore a whole container (99 ms for a small browser, section 5), which is not used here.
Every run checked all texts, the picture after going back (same bytes as before the checkpoint) and four different pictures. Medians of three rounds, systems alternating, lowest and highest in brackets:

| ms | **ours, 1 CPU** | Linux, 1 CPU | Linux, 4 CPUs | gVisor, 1 CPU | gVisor, 4 CPUs |
|---|--:|--:|--:|--:|--:|
| start of Chromium and Playwright | 593 (565 to 642) | 369 | 268 (249 to 289) | 1,014 | 820 |
| first visit | 1,378 (1,146 to 1,814) | 985 | 660 (619 to 714) | 1,697 | 1,771 |
| second visit | 1,286 (1,171 to 1,760) | 1,025 | 602 (594 to 847) | 1,689 | 1,629 |
| fill, click | 143 | 89 | 83 | 249 | 136 |
| checkpoint | under 0.1 | – | – | – | – |
| **go back and read** | **57 (55 to 72)** | 1,337 | 789 (702 to 810) | 1,965 | 1,635 (1,458 to 1,696) |
| picture after it | 123 | 69 | 32 | 81 | 56 |
| **four branches with pictures** | **1,334 (983 to 1,426)** | 4,409 | 1,268 (1,240 to 1,529) | 10,274 | 4,079 (3,411 to 4,276) |
| whole session, without the checks | 5,000 (4,485 to 6,136) | 8,497 | 3,732 (3,623 to 4,340) | 17,382 | 10,355 |

* "Fill, click" adds two medians. The checkpoint is not a freeze: nothing is laid out or learned, so the first steps after going back are slower than usual (153 ms for one word and a click, against 143 before).
* Going back covers everything inside the machine, not what a real web server has already received.

**Chromium's own sandbox is off here, and this is what stands in for it.** Every Chromium process is a separate confined host process under our kernel, so a page cannot read another process's memory, nor reach the host's files or network. But inside the machine
a page that breaks V8 has the guest root's rights: it can open the profile and its cookies, use the machine's network and signal the browser. So today **one machine may hold one tenant's session, and sites inside it are not protected from each other as in stock Chromium**.
Section 4 is the design to switch it on.

**Flags for V8's writable and executable range** (`jit.py`, native, n = 9 to 27): only `--jitless` removes it. Pages 1.02 to 1.06x, elements 1.23x, objects 1.11x, regular expressions 2.6x, loops 11.7x, and `WebAssembly` is gone. Switching off single compilers keeps the 512 MB range.

## 3b. Against Linux and Docker, with Chromium's own sandbox (M)

**What ran.** Headless shell 159 on 4 CPUs, three systems in turn on the same machine: our common base (train 22, `f0463a5`, with all patches of `base/`), Linux itself, and Docker. Same client over the DevTools pipe, own sandbox on everywhere, every answer checked. Docker needs `seccomp=unconfined` for it, so **its own filter is off**.
p50 of all samples; in brackets the lowest and highest median of a round. 25 starts in 5 rounds, 60 light and 60 heavy pages, 15 sessions, 6 script rounds, 2 memory rounds. All numbers: `results/web.txt`; script: `base/web.sh`.

| ms | ours | Linux | Docker |
|---|--:|--:|--:|
| new browser: DevTools answers | 121 (112 to 135) | **48** | 165 |
| new browser: first picture of a page | 274 (248 to 299) | **136** | 254 |
| ten new ones at once, the last | 1,291 | **560** | 950 |
| **browser that is ready: first DevTools answer** | copy: **13** (10 to 15), largest 21 | it runs already | it runs already |
| **the same, picture of a new page** | copy: 101 (85 to 116) | 75 | 79 |
| the same, picture of the page it holds | copy: 36 (27 to 38) | - | - |
| ten copies at once, each with a new page, the last | 474 | - | - |
| light page and picture, once running | 64 | 49 | 56 |
| heavy page and picture, 13 MB of script and fonts | 783 | 467 | 468 |

The last two without Chromium's own sandbox: 64, 50, 52 and 795, 479, 478. So the sandbox costs nothing measurable once a page loads. "Ready" means one browser per user for us, and only **a new tab in the same browser** for the other two, which separates nothing.

**A session as an agent has it** (open the heavy page, click, type, press, read, picture, back to the loaded page, another way):

| ms | open | click | type | press | read | picture | back | other way | all |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| ours | 750 | 48 | 17 | 11 | 2.3 | 21 | **52** | 53 | **938** |
| Linux | 480 | 11 | 11 | 7 | 1.4 | 10 | 508 | 26 | 1,043 |
| Docker | 479 | 8 | 10 | 7 | 1.5 | 10 | 505 | 31 | 1,042 |

The checkpoint takes 2.6 ms. With one return the whole session is about level; each further return saves about 450 ms. "Back" on the others is a new tab that loads the page again.

| memory, MB each | ours | Linux | Docker |
|---|--:|--:|--:|
| 10 waiting with a page | **9.2** | 62 | 80 |
| 50 waiting | **6.7** | 47 | 65 |
| 10 that load pages all the time | 235 | 273 | 274 |
| the same, pages per second in all | 14.9 | **20.9** | 17.1 |

One copy alone I cannot give: the host's memory moves by up to 100 MB by itself. The template is not in these figures.

| script load | ours | Linux | Docker | ours against Linux, each round |
|---|--:|--:|--:|---|
| Speedometer 3.1 (more is better), before `giveback.patch` | 11.9 | 17.6 | 18.4 | **0.65 to 0.73** |
| a loop, ms | 418 | 519 | 390 | 0.64 to 1.01 |
| 8,000 elements with layout, ms | 310 | 222 | 239 | 0.71 to 2.02 |
| objects and JSON, ms | 649 | 364 | 360 | 1.54 to 1.94 |

Speedometer ran from local files and without one of its 20 suites (Perf-Dashboard needs `fetch`), so its number is not comparable with published ones.

**Where the time of a copy goes** (counters of our kernel, 9 rounds). First answer: 3 faults and about 100 stops are left; the time goes to copying about 4,900 pages ahead that the template learnt (9 ms, spread over CPUs). Of the new page the **load is the largest part, about 56 of 100 ms**, then the picture (29) and the first answer (17).
The load makes 3,400 calls, nearly all of them messages between Chromium's processes: `epoll_wait` 1,030, `sendto` 500, `futex` 430, `recvmsg` 390, `write` 250, `read` 230. Our kernel's lock is held for 21 ms of it and threads wait 17 ms for it, both summed over four CPUs. Faults, once the main cost, are down to 300 and 6 ms.

**What I changed for this.** Two steps were the slowest against Linux, and faults were the reason both times:

| | before | now | Linux before / now |
|---|--:|--:|--:|
| copy, first answer | 29.6 | 13 | - |
| copy, picture of its page | 72 | 36 | - |
| ten copies at once, the last | 692 | 474 | - |
| ready browser, new page and picture | 167 | 101 | 81 / 75 |
| picture in the session | 31 | 21 | 12 / 10 |
| light page and picture | 94 | 64 | 52 / 49 |

1. **Shared memory is given ahead** (`base/shared.patch`, 30 lines). Chromium paints into shared memory, and about 1,000 of the 1,130 faults of one picture were first writes there, one page each. Now the pages behind a written one come along, up to 64. About 130 faults are left. `spaces/shared.c` checks that no other process sees an old page; with the notice to the others taken out, it finds wrong data.
2. **Copies come from a template**, with functions the base already had (`lay_out`, `learn`): pages in order, mappings planned, and what the first steps write copied ahead. Takes 0.4 to 0.7 s, once per template. My earlier runs used plain copies.

Tried and left out: preparing each checkpoint for a return (`expect_return`). It makes the checkpoint 52 ms dearer and the return about 6 ms cheaper.

### Why scripts were slower: memory that V8 gives back (M)

A loop is as fast as on Linux, but objects took 1.5 to 1.9 times as long. The cause is one habit of V8: **its collector gives back small free pieces of 16 to 48 KB with `MADV_DONTNEED`, about 20 MB per load, and uses them again at once.** On Linux that is cheap. For us each piece cost an unmapping, and each page a stop, a new page and a new mapping: 600 calls, 850 faults and 20 ms of mapping per load of about 100 ms.
It is not the size of host pages: Linux without large pages takes 70 ms instead of 66.

`base/giveback.patch` (60 lines) fills such pieces with zeroes and leaves them mapped. The program sees the same. Limits: private memory without a file, at most 64 KB a call, only pages the process owns alone, at most 32 MB idle per process or an eighth of the guest's free memory.

| 8 rounds in turn | before | with it | Linux |
|---|--:|--:|--:|
| Speedometer 3.1, mean | 11.9 | **13.8** | 17.9 |
| against Linux | 0.66 | **0.77** | 1 |
| our objects load, first five in a new tab, ms | 626 | 570 | 398 |

An active browser holds more, about 253 MB instead of 208 (3 rounds; Linux 273). Waiting copies stay as they were. Two versions with a smaller limit were **slower than doing nothing**: one cut mappings into single pages, one searched for reusable pages too often.
What remains is mostly new memory: the first loads in a tab take 1.4x, later ones about 1.1x.

### Is the lock worth it? No (M)

Of the 5,070 calls of a light page and its picture 1,368 find something ready: 619 `epoll_wait`, 536 `recvmsg`, 213 `futex` wakes with nobody waiting. I made these calls dearer inside the lock, 5, 10 and 20 us each: the page gets 0.52 ms slower for each ms added, and the same (0.55) if all calls get dearer.
A section under the lock takes 4.3 us. Taking those calls out of the lock would therefore save about **3 ms of 61, 5 %** (C); about 10 % if they cost nothing at all, stop included (C, 5 us a stop assumed). `gift.rs` answers only files in the worker, none of these. The bar was 15 %, so I did not build it. An earlier version of this section named the lock as the next step; that was wrong.

**What I would do next** (C): (a) the first use of new memory, which is what is left of the gap in scripts; (b) for a new browser, 5,700 calls and 2,400 faults before the first answer, mostly the loader and the reading of files: keep a template of the started browser, then nobody needs a new one; (c) the click after a checkpoint takes 48 ms and the next one 5 to 9, as the first touch copies pages again: learn from the step before.

## 4. Design: Chromium's own sandbox on our kernel

All five steps are built for the common base (see the end of this section). The table of steps is the plan from before; what differs is said there. Read from Chromium's source and from a trace and `/proc` of the sandboxed native browser (`filters.py`, `filters.txt`).

**First: three promises our kernel breaks today** (`native/promise.c`, `native-promise.txt`, M; the same lines are in the product's kernel):

| A root program asks | Linux | our kernel |
|---|---|---|
| `capset` to nothing | done: other users' files closed, no `chroot`, no `setuid` | says yes, **changes nothing** |
| `PR_CAPBSET_DROP` | done | says yes, **changes nothing** |
| `PR_SET_DUMPABLE 0` | done | says yes, **still dumpable** |

A daemon that starts as root and gives up its rights keeps them all, and does not know it. This matters for every program, not only Chromium. Refusing with `EPERM` would be honest at once, but could stop programs that work now; carrying it out is step 1 below.

**The fix for the product, as a patch: `native/capabilities.patch`** (M). Applied to the product since 3a3feb7.

* Every process has the five real sets, "keep capabilities" and "dumpable", with Linux's rules at `setuid`, `exec` (set-id files, `no_new_privs`) and `fork`. Each place that asked "is it root?" asks for the one right it needs. `/proc/PID/status` tells the truth.
* `tests/guest/caps.c` prints 253 lines about all this. Every line is the same as on Linux 6.18, the half with `exec` too.
* On e2f13a8 with the patch: 280 tests pass, 0 fail, with real Alpine, Debian, Python and Postgres images. CPU, JIT and verifier tests ran on ba9febc only and pass. One test was skipped (the published Python client). Replay is the same on every engine that ran here (x86-64); the aarch64 targets were not run.
* Compat suite on ba9febc: 203 of 220 pass, **before and after**; the 17 failures are the same ones, so they are not from this patch.
* 1,500 rounds of small programs in a shell: 0.71 to 1.01 s with, 0.70 to 0.97 s without. No difference seen, but the spread is large.
* Guest version and snapshot format each go up by one: **old snapshots do not load any more**.

What programs of the official repositories do (`native-capabilities.txt`):

| Program | product today | with the patch |
|---|---|---|
| `setpriv --reuid=...` | **fails**: "setresgid failed" | works |
| `setpriv --dump`, `capsh --print` | **never end** | work |
| `gosu`, `su-exec`, `sudo`, `su`, `apt-get` with its `_apt` user | work | work |
| `sudo` under `no_new_privs` | not reached | refuses, and says why |

Left out: rights belong to the process, on Linux to each thread; no rights stored in files (we have no extended attributes); of the "securebits" only "keep capabilities", the others are refused.

**What else says yes and does nothing** (`native/promises.c`, `native-promises.txt`, M). The state of the prototype; what became of it on the common base stands below. The ones that protect something first:

| Accepted | but |
|---|---|
| seals on a `memfd` (`F_ADD_SEALS`) | still writable. A program that shares memory with one it does not trust relies on this |
| `RLIMIT_CPU`, `NPROC`, `DATA`, `MEMLOCK`, `SIGPENDING` | no limit. `AS`, `FSIZE` and `NOFILE` do hold |
| `SO_ATTACH_FILTER` | filtered messages arrive |
| `MADV_DONTFORK` | the child still has the memory |
| `/proc/self/setgroups`, `uid_map` (real with `base/namespaces.patch`), `oom_score_adj`, `/proc/sys/kernel/hostname` | writing says yes, also for a user, and changes nothing |
| `SO_BINDTODEVICE`, `SO_MARK`, `TCP_MD5SIG`, unknown options of IP, TCP and of unknown levels | no effect, no error |
| `sched_setscheduler`, `sched_setaffinity`, `ioprio_set`, `personality` | no effect, also for nonsense, a user without the right, or a process that does not exist |
| `mlock` of nothing mapped, `mlockall(0)`, unknown `membarrier` commands, `SHM_LOCK` of no segment or another user's, `O_NOATIME` on another user's file, `SO_TIMESTAMP` | Linux refuses; or, for the last, sends the time |

**On the common base** (`base/promises.patch`, 900 lines; tests `spaces/seals.c` and `socks.c`, M). The rule: do it, or give the error Linux gives where the thing is missing. A refusal can break a program that ran by luck, so I looked at who asks.

| Now really done | Refused, with an error | Still yes without effect, on purpose |
|---|---|---|
| seals on a `memfd`: write, shrink, grow, and the seal on seals | socket filters, BPF, `TCP_MD5SIG`, TLS in the kernel (OpenSSL goes on without) | `IP_RECVERR` and `TCP_USER_TIMEOUT`: from what I know of them, the C library's name lookup and gRPC ask for these |
| `MADV_DONTFORK` | `UDP_SEGMENT`, `UDP_GRO`: also when only asked for, as QUIC libraries probe that way | `IP_MTU_DISCOVER`: Chromium's QUIC asks |
| `SO_BINDTODEVICE` for `lo` and `eth0` | joining a multicast group (`ENODEV`); huge pages for a `memfd` | sizes of buffers, priorities, `ioprio_set`: hints |
| arrival time, TTL, TOS and target address beside a message; `SO_RCVLOWAT` | processes that share descriptors but not memory (`CLONE_FILES` alone): each had its own copy before | |
| who sent a message: a forged process or user number is `EPERM` | unknown kinds of data beside a message, unknown levels | |

* **67,584 calls with socket options** (each option, six kinds of socket, odd values and lengths), as a user and as root, against Linux: we never say yes where Linux says no, and never give another value, apart from sizes of buffers and a few defaults and roundings. What Linux takes and we refuse is printed by `spaces/table.py`: mostly rare options. IPv6 is not compared, as this host has none.
* Seals and `MADV_DONTFORK`: 92 lines the same as on Linux, 300 random rounds of marking and forking among them.
* Programs before and after: Python (asyncio, multiprocessing, shared memory), Node (cluster, UDP), OpenSSL, curl, Redis, D-Bus, PHP, Perl, Ruby. Nothing that ran before fails. I had first refused `SO_BINDTODEVICE`; `curl --interface lo` failed, so now it works. `sshd` was not here to test.
* Calls cost the same (medians of 15 runs: pipe-like socket 9.1 and 8.8 us, write to a `memfd` 4.60 and 4.58, fork 205 and 205).
* **A fault of mine, found on the way:** in the version for train 14, a filter that killed its thread ended the whole machine. The test for filters was not in the script that I run after each move. It is now, and the patch is fixed.
* The limits (`RLIMIT_CPU` and others), `oom_score_adj`, `/proc/sys`, the scheduler calls and `personality` are done by the conformance session. Both patches change the socket options; for those, take this one.

**What Chromium really has, natively** (M):

| Process | Filter | Process namespaces | Root folder | User and network namespace |
|---|---|---|---|---|
| browser, network service | none | the machine's | the machine's | the machine's |
| graphics, and its file broker | 648 and 645 instructions | the machine's | the machine's | the machine's |
| fork helper | none | its own, as process 1 | empty | own |
| renderer | 666 instructions | **one more of its own**, as process 1 | empty | the fork helper's |

So the network service is not confined by Chromium on Linux in this build either. The renderer is the one that counts.

**What it checks.** It believes the answers of `clone` and `unshare`, and that the files `/proc/self/ns/user`, `pid` and `net` exist. Beyond that it does look: it is process 1; it has one thread; `/proc` is gone after `chroot`; no folder is still open; all capabilities read zero after dropping; `prctl` and `seccomp` with a null filter give `EFAULT`.
It never tests that a filter or the network namespace works. **A kernel that only pretends would pass**, so our own tests must prove each wall from inside.

**What can be real, and what it costs** (sizes C; our kernel has 12,200 lines):

| Step | Real meaning in our kernel | Lines | Cost while running |
|---|---|--:|---|
| 1. Capabilities | four sets per process; the 21 places that ask "is it root?" ask for the one right they need. Kept rules for `exec` and `setuid` | 150 | none |
| 2. Filters | our kernel runs the guest's filter before anything else it does for a call. Answers: allow, error, trap (`SIGSYS`), kill; the rest is refused when the filter is installed. Kept over `fork` and `exec`, only ever added; all threads at once on request | 250 | 13 to 41 instructions per usual call (M), so under 0.1 us beside 2.6 (C) |
| 3. User namespace | an owner of capabilities, nothing more. Inside it only two rights exist: `chroot`, and making process and network namespaces. All else that Linux would allow is refused. One id can be mapped: one's own | 120 | none |
| 4. Process namespaces | a tree; each process has a number per level. Others outside cannot be named: not by `kill`, `wait`, `/proc`, or a sender's id. The death of process 1 ends all | 250 | none |
| 5. Network namespace | own ports and own abstract socket names; no way out, not even loopback, which starts switched off | 100 | none |
| Never pretended | time namespaces, listeners for filters, `ptrace` of others. (The plan also had mount, System V and host name here; `bwrap` needs them, so they are real now) | 0 | refused as now |

About 900 lines without tests (C). Step 4 is the risky one: about 170 lines of our kernel use process or thread numbers, and one forgotten place is a hole.

**Rules**

1. A call either has its full effect or is refused. Each step brings tests that try to break out from inside, on our kernel and on Linux with the same expected answers.
2. Whatever answers a call without our kernel must obey the filter too. The clock page may stay, as on Linux. The native prototype's new pool for small `mmap` calls must be **off in a process with a filter**, unless the filter allows both calls whatever their values are.
3. The wall between two guest processes is the host process around each address space. Guest code there can make no host call. The helper beside it can map any page of the machine, but takes its orders from a page the guest cannot write, and keeps everything else in registers. **Chromium's walls between sites would rest on that too**, so that helper deserves the same attacks as the outer wall.
4. If we swap in the wall of `arch-sameisa.md`, or put several guest processes into one host process, rule 3 must be shown again.

**Order:** 1 and 2 are useful for every program and small. With 1 to 3 plus `chroot` a renderer loses files and most calls; 4 and 5 complete it. 

**Steps 1 and 2 are built in the native prototype** (M; `caps-native.patch`, `seccomp-native.patch`: 280 lines; `seccomp.c`, `native-seccomp.txt`).

* Rights: the 253 lines of `caps.c` are the same as on Linux. `promise.c` finds no broken promise in the prototype any more.
* Filters: threads have them, forks and `exec` keep them, "all threads at once" works. Answers: allow, error, signal, kill thread, kill process. Handing calls to another process is refused.
* 130 lines of rules and of ways around a filter are the same as on Linux: small mappings (the pool goes when a filter comes), a call repeated after a signal, forged numbers, taking a filter off.
* **60,000 random filter programs** and **Chromium's three real filters** (468 call numbers, 12 sets of arguments each) give the same answer as the host's kernel, every time.
* They survive saving the whole machine to bytes and reading it back, about 95 times during the tests.
* Cost: 3 to 5 ns a step. Chromium's filters need 13 to 41 steps, so about 0.1 us on a call of 3.5 us. Pages and forks of the browser take as long as before.
* A trap on the way: our kernel marks "wait" and "done" with error numbers 1000 to 1002. A filter may answer with any number up to 4095, so it could have forged them. Its answers no longer pass as errors.
* Known differences: Linux allows fewer very long filters on top of each other (3 of 4,096 steps, we 7). We report "core dumped" also when dumps are off, as before.
* **Seen on the way:** call 335 (`uretprobe`) passes every filter on recent Linux by design, so also the host's filter around our guests. From guest code it only ends in `SIGILL`, on Linux and here (M).

**Step 2 on the common base** (several CPUs; `base/seccomp.patch`, `base-seccomp.txt`, M). The same rules, programs and real filters on 1 and 4 CPUs, all as on Linux. New: a race, in which threads call and map while others put filters on themselves or on all. No call that began after a filter was on passed it. It holds with memory commands delayed, in copies, and through bytes. Three deliberate faults in the kernel were all found, one only after I added a case for it. The lanes need not be frozen: taking the pool away is one atomic step per word. A lane may know the old address a little longer, but finds the pool closed. If the guest opens it by force, it only gets memory it had.

**Steps 3 to 5 on the common base** (built on train 6, now for train 22; `base/namespaces.patch`, a page for reviewers in `base/REVIEW.md`, 2,300 lines more; tests in `spaces/`, results in `base-spaces.txt`, all M).

`bwrap` needs more than Chromium: it builds a root folder out of mounts. So user, process, network, mount, host name, System V and cgroup namespaces are real, with `mount` (bind, tmpfs, proc, devpts), `umount`, `pivot_root` and `chroot`.

| Goal | Result |
|---|---|
| Chromium without `--no-sandbox` | 20 of 20 pages right on 4 CPUs. The renderer has a filter, no rights, its own user, network and process namespace, is process 1 there, and its root is the folder of an ended process, as natively |
| what that costs | page dump, fresh browser: 311 to 325 ms with, 309 to 319 without (5 runs each). To DevTools 146 to 158 against 100 to 124, to the first screenshot 349 to 361 against 303 to 347. Open and new tabs, scripts, copies: no difference seen |
| `bwrap --unshare-all` with a shell | works, and 30 lines about what it can see and do are the same as on Linux: no process outside, no signal to one, no write to `/` or `/etc`, no way to take off a cover or make a mount writable again, only its own network |

How it is tested, always against the Linux underneath, on 1 and 4 CPUs:

* **`walls.c`, 351 lines as a user and 345 as root, all the same as on Linux**: names and numbers across namespaces, signals, `/proc`, ids in files and messages, ports and abstract names, mounts, locked flags, `noexec`, `nosuid`, `chroot` and a folder moved out of it, System V. 100 repeats without a difference.
* **6,000 random sequences** of 40 mounts, renames, unmounts, pivots and new namespaces. After each step the whole tree and the mount list are compared. This found about a dozen faults of mine that the written cases had not. 9 sequences still differ: this host's kernel says `EACCES` for `..` of a covered folder whose namespace is gone. I found no rule for that in Linux; ours gives the folder itself, so nothing is shown. The fuzzer leaves out unmounting one's own root (Linux makes the file system read-only, we say `EBUSY`). In sequences of 100 steps 32 of 3,000 differ, 31 by that `EACCES`. The last one is a mount on a file with two names: it covers both here, one on Linux.
* **The sequences I had first left unexplained hid a real hole.** If somebody outside the sandbox removed the second name of a covered file, the cover came off and the sandbox read the hidden file. Fixed, with a test. Three smaller faults were there too (a file whose owner has no number, a deleted folder as source, `getcwd` of a deleted folder).
* Programs in namespaces while the machine is copied and set back, also with memory commands delayed: all copies run to a good end. 
* The base's own tests give the same result with and without the patch, `make -j4` and the capability lines included. One control ("no limit on rounds") does not fail on this host, in either version. Calls on files, forks and `/proc` cost the same within the noise.
* A pile of mounts on one place first kept one program busy for more than half a minute. Now 1,024 per namespace are the limit, and no call holds the lock longer than 50 ms.

**Refused, with an error:** time namespaces; `setns` and opening the namespace files; shared mounts; `size=` for a tmpfs, so `bwrap --size` fails; moving a mount; other file systems; namespaces of single threads, as they belong to the process here; changes by netlink in the first namespace.
**Different and harmless, as far as I know:** pseudo-terminals are numbered over the whole machine; the mount list names a removed source folder differently.

**A renderer that has been taken over** (`spaces/hostile.sh`, `base-hostile.txt`, M). Code of mine runs in Chromium's renderer after the sandbox is on, and tries about 120 things: files, network, other processes, signals, `/proc`, shared objects, rights, rare calls, and every call number with nonsense.

* With all locks, the 118 lines are the same as on Linux: no file opens, no network, no process within reach.
* Without the filter, the namespaces alone still hold: no file, process or connection outside. Where the answers differ, ours mostly refuses more. The browser's System V memory can be read by its key, on Linux too.
* Without any sandbox the same attacks work, so the test can see a hole.

It also found **two faults of the common base**, fixed in `base/signals.patch`. If data and a signal came together, `read`, `poll`, `accept` and others reported the signal: 1,000 times of 1,000 on one CPU, never on Linux. And `alarm` with garbage in the upper half of its argument rang at once.

What this does not show: an attack made for the code of our kernel. The wall between two guest processes is still the one of rule 3.

## 5. State of the art

Read through a page summariser unless marked **[raw]**, which I checked in the source text. Numbers of vendors are their claims.

**Copying and restoring**

* gVisor, November 2026: 2 GiB sandbox without KVM restored in 71 ms from the page cache, 939 ms from a slow disk; before 651 and 5,106 ms. [raw] ([blog](https://gvisor.dev/blog/2026/11/12/checkpoint-restore/))
* TimeTravelContainer: a gVisor derivative, no root, no KVM, forks running containers, Chromium included: 0.34 s pause while drawing WebGL on a GPU, 288 ms with KVM. [raw] ([GPU notes](https://raw.githubusercontent.com/NVlabs/TimeTravelContainer/master/g3doc/proposals/ttc_gpu_gfx_nvproxy.md), [paper](https://arxiv.org/pdf/2611.32255))
  Its smallest fork takes 2.04 ms, 1.97 of them for encoding kernel objects, and memory size hardly matters ([audit](https://raw.githubusercontent.com/NVlabs/TimeTravelContainer/master/g3doc/proposals/timetravel_ttc_audit.md)). It says itself that it is not reviewed for hostile tenants. [raw] ([limits](https://raw.githubusercontent.com/NVlabs/TimeTravelContainer/master/g3doc/user_guide/ttc_limitations.md))
* Firecracker maps the snapshot privately and loads on demand; it calls resuming one state twice insecure ([docs](https://github.com/firecracker-microvm/firecracker/blob/main/docs/snapshotting/snapshot-support.md)). Cloud Hypervisor added on-demand restore through `userfaultfd` ([releases](https://github.com/cloud-hypervisor/cloud-hypervisor/releases)).
* Loading the pages used last time ahead: REAP removes 97 % of faults, 3.7x faster cold starts ([paper](https://arxiv.org/pdf/2101.09355)); FaaSnap is 1.4x faster than REAP ([paper](https://www.sysnet.ucsd.edu/~voelker/pubs/faasnap-eurosys22.pdf)). Spice (2026) finds that restoring **metadata**, not memory, dominates: 0.9 to 7.5 ms against 2.6 to 749 for CRIU, with a kernel module ([paper](https://www.usenix.org/system/files/osdi26-holmes.pdf)).
* Forks with a changed kernel: on-demand-fork 1 GB in 0.10 instead of 6.54 ms ([paper](https://www.cs.purdue.edu/homes/pfonseca/papers/eurosys21-odf.pdf)). TClone forks whole desktops with Chromium and is still near 10 s at 16 copies ([paper](https://arxiv.org/pdf/2605.17320)). With KVM, Picobox branches a 2 GB environment in 3.4 ms ([paper](https://arxiv.org/pdf/2612.16603)). Groundhog rewinds a process in 3.7 ms ([paper](https://www.mpi-sws.org/~dg/papers/eurosys2023-groundhog.pdf)).
* CRIU: needs a capability of the host's own namespace ([manual](https://raw.githubusercontent.com/checkpoint-restore/criu/criu-dev/Documentation/criu.txt)); a Chrome renderer once failed on its huge mappings ([issue](https://github.com/checkpoint-restore/criu/issues/2365)).

**Kernel features.** Nothing new makes an unprivileged fork much cheaper. `fork` already skips page tables of mappings without private pages ([source](https://raw.githubusercontent.com/torvalds/linux/master/mm/memory.c)); shared page tables (`mshare`) are a proposal ([LWN](https://lwn.net/SubscriberLink/1072333/c5c762d9490916e5/)); spawn templates gained 2 % and were rejected ([LWN](https://lwn.net/Articles/1076018/)).
EROFS can share cached file pages between images since 7.0, with privileged mounts ([pull](https://lkml.iu.edu/hypermail/linux/kernel/2602.1/00605.html)). KSM merges private pages only, not files ([docs](https://docs.kernel.org/admin-guide/mm/ksm.html), not opened). Huge pages for files are system settings we cannot count on ([docs](https://docs.kernel.org/admin-guide/mm/transhuge.html)).
sched_ext replaces the CPU scheduler through BPF for the whole host ([docs](https://docs.kernel.org/next/scheduler/sched-ext.html)), so not for a container. I found no Chromium start study for it, for composefs or for io_uring. Neither did I find Chromium on Gramine or OSv.

**Chromium itself.** I found no published breakdown from `exec` to first paint for headless Linux.

* The [zygote](https://chromium.googlesource.com/chromium/src/+/HEAD/docs/linux/zygote.md) forks renderers from a prepared process, before it has threads. It is the same idea as ours, one layer down.
* The [headless shell](https://developer.chrome.com/blog/chrome-headless-shell) is a thin wrapper without desktop features; new headless is full Chrome.
* [`--single-process`](https://chromium.googlesource.com/chromium/src/+/HEAD/docs/process_model_and_site_isolation.md) "prevents the use of the sandbox"; `--no-zygote` requires `--no-sandbox` ([source](https://raw.githubusercontent.com/chromium/chromium/main/content/app/content_main_runner_impl.cc)). Android WebView runs graphics and network inside the browser process but keeps a separate, sandboxed renderer ([docs](https://chromium.googlesource.com/chromium/src/+/HEAD/android_webview/docs/architecture.md)): the same split as our five processes.
* Compact relocations and the start-up order of functions are not wired for Linux in [this build file](https://raw.githubusercontent.com/chromium/chromium/main/build/config/compiler/BUILD.gn). Gain at most part of the 12 ms.
* V8 without its compilers: about 40 % slower on Speedometer in 2019 ([V8](https://v8.dev/blog/jitless)). It would remove writable code, at that price.
* Duplicate secrets in clones, and what kernels can and cannot do: [paper](https://arxiv.org/abs/2102.12892), [Firecracker](https://raw.githubusercontent.com/firecracker-microvm/firecracker/main/docs/snapshotting/random-for-clones.md). The kernel can reseed itself; programs are not told.

**Hosted browsers**

| | Isolation | How they are fast | Time |
|---|---|---|---|
| Kernel | VM | pool of running browsers, else fork of a snapshot | under 20 ms from the pool for 99 %, under 550 ms otherwise [raw] ([blog](https://www.kernel.sh/blog/firecracker-faster)) |
| Browser Use | Firecracker | snapshot just **before** Chromium starts | create 825 ms, p99 1.35 s; Chromium itself 545 ms [raw] ([blog](https://browser-use.com/posts/firecracker-browser-infra)). In June they announced a snapshot after the start, aiming at 50 ms [raw] ([thread](https://news.ycombinator.com/item?id=48556561)) |
| Tilion, Notte | not disclosed | not disclosed | 96 and 115 ms on the leaderboard [raw] |
| Cloudflare | container per browser | pool of warm browsers | no start time given ([blog](https://blog.cloudflare.com/browser-run-containers)); 581 ms on the leaderboard |
| Browserbase | sandbox per session | not stated | 382 ms on the leaderboard |
| AWS AgentCore | microVM | not stated | 2.6 s on the leaderboard |
| Steel, Anchor, Hyperbrowser, Browserless | VM or not stated | Anchor: warm pool | Anchor 2.7 s; Steel and Hyperbrowser failed all runs that day |
| TinyFish, Kernel's older images on Unikraft | microVM | resume from a snapshot | 10 to 50 ms, measured point not defined ([1](https://unikraft.com/customer-stories/browser-isolation-for-agents.md), [2](https://unikraft.com/blog/millisecond-headless-browsers)) |

[Browser Arena](https://browserarena.ai/), 24 December 2026: create, connect, open `example.com`, release; median of 100 runs in sequence, ten warm-up runs dropped. The code is open; the maintainer, Notte, takes part. These times contain network, ours do not,
and a pool costs memory while it waits. On Lambda, restoring a snapshot with Chromium running took 0.49 to 0.97 s ([test](https://www.scrapingbee.com/blog/playwright-puppeteer-aws-lambda-web-scraping/)); unpacking the serverless package alone takes 2.4 to 3.2 s.

**Other engines.** Lightpanda opens its port after 33 to 36 ms with 11 MB against 173 to 178 ms and 366 MB for Chrome's shell ([test](https://computingforgeeks.com/moli-headless-browser-linux/)), but only 379 against 432 ms to a first page ([test](https://gologin.com/blog/obscura-review/)), and it does not draw: screenshots are text.
Servo passed 61.6 % of web platform tests by score at the end of 2025 ([Igalia](https://blogs.igalia.com/mrego/servo-2025-stats/)). WebKit saves some memory (588 against 706 MB at peak, [test](https://datawookie.dev/blog/2025/06/playwright-browser-footprint/)) and gives up DevTools and Chrome's identity. **None replaces Chromium when a page must look and behave as in Chrome.** Lightpanda is a good second choice for text only.

## 6. A new perspective

What others do: snapshot a whole machine (KVM), or serialise a user-space kernel's objects (gVisor, TTC), or keep a pool. What seems unused: **a machine whose kernel state is one value that clones in microseconds, whose processes are filled before they are needed**, so that there is nothing to serialise and hardly anything to create.

| # | Idea | Verdict |
|--|---|---|
| 1 | Copy a frozen, warmed browser by forking prepared holder processes | **Taken**, with spare processes filled ahead instead of holders |
| 0 | Map memory in long runs, so that the host serves first writes | **Take next**: faults are the largest cost of a page. Left to the native session |
| 2 | Pipes, sockets, `epoll` and events as data in the family's shared memory | **Dropped** after test 9: calls cost at most 8 % |
| 3 | New random state, clock, identity on waking | **Taken, from outside**, without a patch to Chromium |
| 4 | One browser, one context per user | Reject across tenants: one browser process holds everyone's data. Fine within a tenant |
| 5 | Pool of running browsers | Keep as a fallback: fast, but 57 to 70 MB each, and used ones must be thrown away |
| 6 | Snapshot just before Chromium starts | Reject: leaves the largest part |
| 7 | Freeze with the page already loaded, per site | Later: best time of all, but pages age and carry cookies. Within one tenant's session it is simply undo |
| 8 | `--single-process`, so that no memory is shared | Reject: crashed here, no walls between sites, unsupported upstream |
| 9 | Own copy-on-write for shared memory | Reject: copying 3 MB takes 1.6 ms |
| 10 | Restore through CRIU | Reject: needs root, refuses the sandbox, 80 ms |
| 11 | Compact relocations, prelinking, function order, profile-guided build | Later: at most 12 ms, and only for the one start that makes the template |
| 12 | Huge pages for code and heap | Not ours to switch on in a container |
| 13 | Create processes only when they first run | Take as a detail: 1 ms |
| 14 | Load the recorded working set ahead | Take as a detail: reading pages is 1.5 to 5 ms of the copy |
| 15 | No compilers in V8, to forbid new code | Option for high security only |
| 16 | Lightpanda or Servo instead | Reject as a replacement |
| 17 | Draw outside: ship commands of all tenants to one graphics process | Reject: shared process, large attack surface |
| 18 | Take screenshots by commanding frames rather than waiting for them | Test soon: could keep the 35 ms without an unlimited frame rate |
| 19 | Rewind a used browser instead of making a new one | Reject between users: too much must be proven clean. Good as undo |

### Idea 0: no faults of our own

**Mechanism.** When Chromium asks for memory our kernel maps the whole range at once, onto consecutive frames or as the host's own private memory, instead of page by page at the first touch. The host then serves the first write itself.
**Time.** An opened page has 1,310 to 1,500 faults served by us and 17 to 23 ms in mapping and handling them (M). Most of that would go. It would also shorten the first page in a fork.
**What kills it.** A machine is then no longer a value: changed pages must be found and collected at each freeze (0.3 to 1 us each, estimate of the native report). Memory filled in advance and never used.
**Cheapest test.** Raise the prototype's write-ahead from 32 to 256 pages for new anonymous memory and count.

### Idea 1: fork a warmed browser

Built and measured, section 3. Open: 119 ms to a first new page. Of that Chromium's own work and messages are about 81 ms, mappings 15, copying ahead 12, faults 7. So parallel threads matter more here than anything in the fork itself.
**Cheapest next test.** Which of the 1,870 calls and 27 forced switches of that page wait for another thread; then two guest threads on two CPUs.

### Idea 3: renewal from outside

Built for `Math.random()`, table in section 3. **What kills it:** a V8 that changes its generator (the search then finds nothing, and the template must be refused), and values that scripts took before the freeze. So freeze a neutral page, or one of the tenant's own.

### Idea 2: kernel state as shared memory (dropped)

Pipes, sockets and `epoll` as data in memory shared by the family, handled without the broker. Even if every message were free, a page would gain at most 7 or 8 % at 2.6 us per call, and with the clock page there are only 2,000 calls left. Against that stands a real loss: a broken renderer could write into rings of others.
Had it been built, the rule would have been: the broker reads nothing from that memory except lengths and positions, copies them once, checks them against the ring's fixed size, and treats every byte as the sender's claim. Whether Postgres would gain is not tested.

## 7. Safety

* **Chromium's sandbox must be on in the product.** It works on the common base with the patches of section 4, not in the product yet. Its walls guard one site from another; ours guard the host and other tenants. Until it is there: one machine, one session.
* Folding graphics and network code into the browser process is a trade of safety inside one machine for 25 ms and 13 MB. I would offer it only where one machine visits one site or one user's pages.
* A template belongs to one tenant, and holds no cookies, logins or open connections.
* Nine host calls include `mmap` with execute rights. For browsers new code cannot be checked, so containment rests on the host's process boundary, as the isolation report already says.

## What is open (2026-12-24, 23:20 UTC)

| | Where it stands | What is missing |
|---|---|---|
| First DevTools answer of a copy | 13 ms, largest 21; target 10 | 9 ms of copying pages ahead, spread over CPUs. Teaching the template only the first answer gave 9.8 in one run of 3 rounds, but then the page comes later. Not decided |
| New page in a copy | 101 ms; target 80 | the load of the page, 56 ms. The lock is not the lever (5 %) |
| Memory per browser | waiting 7 to 9 MB, active about 253 MB with `giveback.patch` | one copy alone was not measurable, the host moves by up to 100 MB. The template itself is not in the figures |
| Going back | 52 ms against 508; then the first click 48 ms instead of 5 to 9 | learn from the step before |
| Scripts | Speedometer 0.77 of Linux | first use of new memory; not profiled, as `perf` is not here |

**What depends on the merged kernel** (`b706324`): none of my numbers come from it. The table in 3b is from train 22 with my patches, `giveback.patch` from `c572e0a`. After the merge measure again with `base/web.sh`, at least start, memory and Speedometer.
The two patches do not apply to `mote/crates` there as they are. `shared.patch`: memory without a name has its own limit now, and `Fs::room` asks for the file, so the check for room must be rewritten; the rest is moved context. `giveback.patch`: one hunk of two lines of fields and one of their first values are rejected, the logic fits.
Reviewed and found sound: the namespaces and `shared.patch`. **Not reviewed: `giveback.patch`.** Not done: Chromium against a kernel attack with arguments chosen for our code (plan in `base/REVIEW.md`), damaged machine images, pages over a real network.

## 8. Limits of this work

Two local pages, one host, no real sites, no video or WebGL, no network inside our kernel except loopback. On our kernel, unless section 4 says otherwise: one CPU, no Chromium sandbox, headless shell only, a prototype and not the product. The host is itself a VM and noisy: single runs differ by up to 1.6x, so I give ranges.
The gVisor and CRIU tests ran as root in this container. Fault and call prices were injected, which imitates a dearer kernel but not its cache misses.
Order of next steps: (a) the other broken promises, (b) the first use of new memory (section 3b), (c) learning for each checkpoint, (d) real pages over the network, (e) a template that is hours old.
