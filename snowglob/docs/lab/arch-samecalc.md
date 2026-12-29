# Does the second wall change what programs compute?

Status: 2026-12-24, one session of about 80 minutes. Code in `mote/arch/samecalc`, raw output in its `results/`.
Host: 4 vCPUs (Intel with AVX-512 and AMX, itself a VM), Linux 6.18. Numbers are **measured** unless marked otherwise.
"The rewriter" is `mote/arch/sameisa/src/patch.rs`, unchanged; "corrected" is the same file with `patches/correct.patch`.

## The answer

1. **Yes, it did, silently, in an ordinary library.** With the real three sequences, `expq(-95.2)` of the libquadmath that numpy ships returns `-2.46e+905` instead of `4.52e-42`.
   7 of 28 functions gave other results, `expq` for 65 of 4,000 inputs. Nothing crashed, and the check for forbidden bytes accepts the pages.
2. **The largest cause: constants were rewritten as if they were instructions.** Many files keep read-only data in the same segment as code. In 30 of 3,340 program files on this machine the rewriter changed 96,779 bytes of
   constants, symbols, relocations and unwind tables, among them libLLVM, ripgrep, rustc and Python. Postgres died at its first query with LLVM's compiler, in our way of loading (see limits).
3. **Five more mistakes**, each with a small reproducer: `rsp` as an operand (`mov [mem], rsp` stored a wrong value), `jmp` and `call` through `fs:`/`gs:` lost the segment, tile loads read one row again and again,
   labels known only to a computed-goto table were overwritten, and so were functions behind `int3` padding.
4. **One patch corrects all of them.** After it: 0 differences in 1.47 million runs (1.12 million ended normally) of planted code, 0 changed constants and 0 overwritten entry points in the 3,340 files, and equal output of all whole programs tried.
5. **The 25 kinds "not run" are no silent risk:** the rewriter has no replacement for them and puts `int3` there. The program stops instead of computing something wrong.
6. **What remains different by design:** a program that reads its own code sees other bytes, and a signal handler can see an address in a trampoline, which cuts its backtrace short (3 frames instead of 8).

**Do not use the rewriter without the patch.** With it I found no wrong result, but it is younger than the code it corrects.

## How it was tested

* **Planted code** (`fuzz`): random instructions with the forbidden bytes at any place, with neighbours, across instruction and page borders, go through the whole rewriter.
  Original and result run on the processor at the same address from the same random state. Compared: all general registers, flags, x87, vector and mask registers, memory, red zone, and the kind and address of a fault.
  One run in four is stopped after every instruction, and everything below the red zone is overwritten there, as a signal would do. One in four enters in the middle through a jump.
* **Program files** (`progs/audit.py`): without running them, which bytes outside of code changed, and which known entry points lie inside an overwritten region: 15.2 million symbols, stored addresses, addresses taken in code, unwind entries and landing pads, many of them the same place.
* **Whole programs** (`progs/ns.sh`): rewritten files take the place of the originals in a mount namespace of their own, and every replaced place notes that it was reached.
* **More forbidden pairs:** the three real sequences are so rare that a whole numpy run reaches 60 replaced places. `DENSE=seed:n` forbids n more pairs of bytes, chosen at random.
  The same rewriter then replaces 5,000 to 55,000 places per program. Without this, whole programs prove next to nothing.

## Experiments

| # | Hypothesis | Result | Verdict |
|---|---|---|---|
| 1 | The kinds never run hide wrong results | No code is generated for them: `int3`. In planted code 19% of runs end so. In the 3,340 files 2,606 such places, 73 after the patch; most were probably constants taken for code (*argued*) | Refuted: loud, not silent |
| 2 | A rewritten instruction does what the original did | Original rewriter: 1,247 of 405,664 runs differ, 33 kinds; the ones looked at have two causes (`rsp` as an operand, lost segment). Corrected: 0 in 1,474,336 runs; 1,121,556 ended normally and agree, the others fault alike or stop at `int3` | **Refuted**, corrected |
| 3 | Rare forms are covered by random choice | No. A wrong sign, put in on purpose, was missed. `sweep.sh` gives each of 123 forms the same share: 114 ran, 13 differ before the patch, 0 after | Refuted, test added |
| 4 | Tile loads survive | Rows 0, 1, 2 became 1, 1, 1. The patch leaves this instruction without a rewrite | **Refuted**, now loud |
| 5 | Only code is changed | 96,779 bytes of data in 30 files; 63,962 of them in one libLLVM. After the patch 0 | **Refuted**, corrected |
| 6 | Nobody jumps into an overwritten region | Known entry points: 10 in 5 files, 0 after. A computed-goto table filled in by the loader is not seen at all: `progs/labels.c` dies | **Refuted**, corrected |
| 7 | Constants between functions are safe | With more forbidden pairs, all of SHA-224 to SHA-512 in libcrypto gave wrong hashes without any error: the constants lie in `.text`. With the real three this hits 38 places in 8 files here, none seen to give a wrong result | **Refuted**, corrected by leaving them to the check |
| 8 | Whole programs compute the same (corrected) | table below: no difference | Confirmed for these, see the note below the table |
| 9 | C++ exceptions and Go stacks survive | 3,000 rounds with 1,000 exceptions caught, same results; Go panic with stack, 50 goroutines, garbage collector: same | Confirmed |
| 10 | Backtraces from a signal handler survive | Fault at a replaced place: address in the trampoline, 3 frames instead of 8 | **Refuted**, open |
| 11 | Code that reads itself survives | Checksum over `.text` differs. OpenSSL's FIPS module does this (*argued*, not run) | **Refuted**, open |
| 12 | The rewriter for code made at run time (`awkward.rs`) is right | Same two causes as in 2, as it uses the same function. Corrected: 0 differences in 328,656 runs. Only its instructions were tested, not its handling of pages | Partly |

Whole programs, corrected rewriter. "Reached" counts replaced places that really ran, added up over the runs:

| Program | reached, real three | reached, more pairs (runs) | Output |
|---|--:|--:|---|
| 12 hashes, 8 ciphers, signatures on 3 curves, zstd at 3 levels | 56 | 2,003 (4) | same |
| Python: libm, numpy with OpenBLAS, LAPACK, FFT, SQLite, zlib, json, re, decimal, 48 hashes | 60 | 7,749 (3) | same |
| gcc's compiler, `-O3 -mavx2`, 85 KB of assembly | 41 | 7,434 (3) | same |
| Postgres 16, 25 queries, twice: interpreted and compiled by LLVM | 106 | 3,450 (2) | same |
| Node 22: compiled functions, regular expressions, big numbers, crypto, brotli | 82 | 1,894 (1) | same |

The Python run with the real three compared 45 of the 48 hashes, because the script then stopped at the same place both times. The original rewriter passes the gcc and Node runs, too; it fails quad precision, SHA-2, Python with more pairs, and Postgres with LLVM.

**These runs used an earlier version of the patch.** Later I took out a correction for 32-bit addresses, because no test showed it was needed. For 94 files of these programs, with the real three and with one set of more pairs,
both versions write the same bytes (946 parts compared, 0 differ). The other sets of pairs were not compared. Planted code, sweep, `test.sh` and the audit ran again with the final version.

## The patch, and its price

`patches/correct.patch`, a diff of 209 lines on `patch.rs`. The interface stays the same, and `sameisa` built with it (checked with the earlier version). `test.sh` holds nine short tests; all nine fail before and pass after.

* Section headers say where code is. Everything else is never changed, and pages without code lose the right to be executed.
* Entry points come from symbols, relocations, the unwind table, addresses taken in code, and what follows padding.
* `rsp` as an operand is replaced by a borrowed register that holds its old value. Segments are kept. Tile loads are refused.
* The search for a good place for a trampoline gives up after 4 KiB. Before, a hopeless distance cost up to 10 seconds and 16 MiB.
* **Price:** tables between functions are left as they are, so the check refuses their page: 46 pages in 9 files (19 in pandoc, 18 in Python 3.13), against 145 pages before (*measured* with the earlier version). A program that runs such a page stops. The prototype's way for awkward pages, a copy that can be executed but not read, would solve this and number 11, and should be used for them.

## Would the tests notice a mistake?

Nine mistakes were put into the corrected rewriter; see `results/breaks.txt`, and `breaks.sh` to repeat.

| Mistake | Noticed |
|---|---|
| nothing broken | 0 forms with differences, by sweep |
| red zone: 64 bytes instead of 128 | 22016 DIFFER, by random instructions |
| operand relative to rsp off by 8 | 128 DIFFER, by random instructions |
| stack put back with add: flags lost | 9,650 DIFFER, by random instructions, when repeated alone (*) |
| jump targets forgotten | 496 DIFFER, by random instructions |
| lock dropped with an immediate | 18 DIFFER, by random instructions |
| segment dropped with an immediate | 388 DIFFER, by random instructions |
| sub instead of cmp, bytes | 1 forms with differences, by sweep |
| sign of a 32-bit constant | 1 forms with differences, by sweep |
| borrowed register put back too early | 20470 DIFFER, by random instructions |

(*) The first run ended without a summary while two other jobs ran: time limit or a crash of the test program, not established. Three more seeds noticed the mistake, too.

* Random instructions missed three: the lost `lock`, which one thread cannot see (now looked for in the code), the wrong sign, and `sub` for `cmp` with bytes. `sweep.sh` finds the last two, each in one form of 123. So a mistake in one rare form can still be there.
* A tenth mistake, not reading jump tables, changed nothing in gcc's compiler. `progs/labels.c` notices it. So whole programs are weak evidence on jump targets.
* My own first patch broke the return from signals: glibc's unwind entry for it begins one byte early, and I had trusted it. A whole program found that, the generator did not.

## Limits

* The rewritten files ran natively with real system calls, not inside the sandbox. Trampolines lay above the code, for position-independent files, too; the shipped rewriter puts them below. The generator tested both sides.
* Files were rewritten before loading, as at an image build. A sandbox that rewrites at first execution lets the loader read relocations first; Postgres may then fail later or differently. Not tested.
* Not tested: AMD, 32-bit code, several threads writing the same data at a replaced place, transactions, the JVM, ld.so (always left native), Postgres' own regression suite, gcc building itself, Rust backtraces, profilers, images from a registry.
* The test program itself died once (`free(): invalid next size`) in a run of 100 rounds of the second rewriter. Probably planted code wrote into its heap; not looked into. Runs of 50 rounds were clean.
* A fault beyond the 48-bit addresses relative to `rbp` arrives as SIGSEGV instead of SIGBUS.

## Largest remaining risk

**Code and data that cannot be told apart.** The patch believes section headers, symbols and unwind tables. A file without them (stripped by hand, musl, packed programs) falls back to the old guess, and a table there that holds `0F 05` is still taken for a system call and changed silently.
The safe rule would be to change only what is proven to be code, and to run every other page as the execute-only copy. After that comes the jump to a label that nothing in the file names, as in hand-written assembly that computes its target.

## Running it

`build.sh NAME patches/correct.patch` builds `bin/NAME` in `$SAMECALC_WORK`; without the patch, the rewriter as it is. Then `test.sh NAME [libquadmath]`, `sweep.sh BIN`, `breaks.sh`, `BIN fuzz --rounds 100 [--pad] [--away] [--form Lea]`,
`progs/audit.py BIN FILE...`, `DENSE=1:200 progs/ns.sh BIN DIR FILE... -- COMMAND`. The last needs root for the mount namespace and changes nothing outside of it.
