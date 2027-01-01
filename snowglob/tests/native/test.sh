#!/bin/sh
# The native engine's kernel by itself. First, in snowglob/: cargo build --release -p pk --features hostile   Then ./test.sh "" quick (2 min; must end with ALL AS EXPECTED).
# test.sh [ROOT] [--parallel] [quick] [PART...]: the hostile and snapshot tests on 4 CPUs, each with PK_LAG 0 and 100, and the controls, which must fail.
# ROOT holds `evil`, `mt`, `opened`, `shared` and `stack` (guest/setup.sh); by default that of the container xcc. No part named (or `all`): all 13 parts; 30 min.
# --parallel runs parallel-safe parts concurrently (up to NCPUS/4 at once) only on hosts with >= 8 CPUs; smaller hosts print a note and run serially.
#   Parallel-safe (6): book, model, snap, caps, trace, sockets (isolated temp dirs, no fixed /tmp paths, no timing/all-CPU gates).
#   Serial-only (7):   evil (hog <50ms, bloat, fd/limbo races), control (timing-sensitive planted races and memory controls),
#                      machines (timer wake bounds, scheduler/watchdog races, hoard), own (timers/stopsoon/execrace/herd, PK_MB=64),
#                      spaces (1020 mounts <50ms, fixed /tmp/{walls,bwx,mf,socks_x}), programs (make -j4, pytest -n 4, pgbench -c 4),
#                      forks (thousands of Postgres forks using all CPUs and memory).
cd "$(dirname "$0")"; PK=${PK:-../../target/release/pk}; R=${1:-/proc/$(docker inspect -f '{{.State.Pid}}' xcc)/root}; [ $# -gt 0 ] && shift
ALL_PARTS="evil snap control machines forks programs caps own spaces trace book model sockets"
PARALLEL=0; QUICK=''
while [ $# -gt 0 ]; do
  case $1 in
    --parallel) PARALLEL=1; shift ;;
    quick) QUICK=1; shift ;;
    *) break ;;
  esac
done
# shellcheck disable=SC2086
[ $# -gt 0 ] && [ "$*" != all ] || set -- $ALL_PARTS
NCPUS=$(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null || echo 1)
if [ "$PARALLEL" = 1 ] && [ "$NCPUS" -lt 8 ]; then
  echo "note: --parallel needs at least 8 CPUs (this host has $NCPUS); running serially"
  PARALLEL=0
fi
# Of two parts with one name only the first would run, and nobody would hear of it: that happened to `trace` in a join.
d=$(grep -o '^[a-z]*)' "$(basename "$0")" | sort | uniq -d); [ -z "$d" ] || { echo "two parts have the name $d"; exit 1; }
# Old test programs look like faults of our kernel, or test nothing: refused. sockets and forks make their own.
roots() { for p in "$@"; do case $p in sockets|forks) ;; *) echo "$R";; esac; done
  for p in "$@"; do [ "$p" != programs ] || for c in xpy xpg; do docker inspect -f '/proc/{{.State.Pid}}/root' $c 2>/dev/null | grep -v '/0/'; done; done; }
# shellcheck disable=SC2046
r=$(roots "$@" | sort -u); [ -z "$r" ] || guest/current.sh $r || exit 1
bad=0; T=$(mktemp)
# "FEW": nothing wrong was seen, but too little ran to say more; not a pass and no fault either.
say() { if [ "$1" = "$2" ]; then echo "pass  $3"; elif [ "$1" = 0 ] && grep -q "not enough samples" "$T" && ! grep -q "WRONG\|panicked\|copy.* false\|exit None\|exit Some([1-9]\|still running" "$T"; then echo "FEW   $3"; bad=1; else echo "FAIL  $3"; sed 's/stops=.*//' "$T" | head -20; bad=1; fi; }
# A test that cannot run here is no pass: the whole ends with "SOMETHING FAILED".
missing=''; skip() { echo "NOT RUN  $1"; missing="$missing
NOT RUN  $1"; bad=1; }
# what must happen (0: ends well, 1: does not, 2: finds wrong data), title, command
# A control that needs two CPUs to meet may find nothing in its seconds, above all where there are only two: one of four tries has to find it.
t() { try=1; while :; do o=$(once "$@"); case $1$o in 2FAIL*": ok "*|2FEW*) [ $try -lt 4 ] && { try=$((try + 1)); continue; };; esac; break; done; echo "$o"; case $o in pass*) ;; *) bad=1;; esac; }
once() { w=$1; n=$2; shift 2; PK_SECS=25 timeout ${LIMIT:-40} "$@" > "$T" 2>&1; c=$?; [ $c != 124 ] || echo "(ended by test.sh after ${LIMIT:-40} s)" >> "$T"; grep -q "^FAIL\|WRONG\|not enough samples\|copy.* false\|exit Some([1-9]\|exit None\|Err(\|panicked\|still running" "$T" && c=1
  grep -q "^exit 0\|^ok\|exit Some(0): ok" "$T" || c=1; [ $c = 0 ] || c=1
  # A control must fail because the test found wrong data, not because nothing ran.
  [ $w = 2 ] && { grep -q "WRONG\|copy unchanged.*false\|copy run to its end.*bad [1-9]\|copy run to its end *exit None" "$T" && c=2 || c=0; }; say $w $c "$n: $(grep -h "ok\|WRONG\|BROKEN\|not enough\|pools=" "$T" | sed 's/.*stops=.*\(pools=[0-9]*\).*/\1/; s/.*stops=.*//' | head -2 | tr '\n' ' ' | cut -c1-150)"; }
# A control that has something to find only on some hosts: finding nothing is FEW there, no fault; the test above it proves less then.
h() { o=$(t 2 "$@"); case $o in pass*) echo "$o";; *BROKEN*) echo "$o"; bad=1;; *"ok"*) echo "FEW   $1: finds nothing on this host";; *) echo "$o"; bad=1;; esac; }
# What is random starts from SEED and says it. A quick run, as in CI, takes it from the tree: the same commit gets the same test again. New
# ones are for the long run at night.
if [ -z "$SEED" ]; then if [ "$QUICK" ]; then SEED=$((0x$(git -c safe.directory='*' rev-parse 'HEAD^{tree}' 2>/dev/null | cut -c1-7 | grep . || echo 1))); else SEED=$(date +%s); fi; fi
echo "seed $SEED (SEED=$SEED repeats it)"
# How long something takes is judged at night, on a host with CPUs enough. A quick run is about what is right.
[ "$QUICK" ] || export PK_STRICT=1
run_part() { part=$1; echo "part $part"; case $part in
book) # A second record of who maps what (verify/book/README.md), which believes nothing that our kernel counts. The controls are mistakes of the engine.
    b() { w=$1; n=$2; shift 2; o=$(t $w "$n" env PK_BOOK=1 "$@"); [ $w = 2 ] && case $o in pass*"WRONG book"*) ;; pass*) o="FAIL  $n: noticed, but not by the book";; esac; echo "$o"; case $o in FAIL*) bad=1;; esac; }
    for n in 1 4; do b 0 "the book finds nothing wrong: reads, $n CPUs" $PK run $R $n -- reads 2 $SEED; done
    LIMIT=150 b 0 "the book finds nothing wrong: machines that are copied and go back" $PK again $R 4 60 reads steps=60000 $SEED
    b 0 "the book finds nothing wrong: unmapping in many threads" $PK run $R 4 -- evil unmap
    b 2 "control, a frame is free before other CPUs have lost it" env PK_NOLIMBO=1 $PK run $R 4 -- evil unmap
    b 0 "the book finds nothing wrong: a page of a file is punched, and its frame is another file's" $PK run $R 2 -- punch 2000 file
    b 2 "control, a page of a file that moved is kept, and its frame is another file's" env PK_KEEPSTALE=1 $PK run $R 2 -- punch 2000 file
    b 0 "the book finds nothing wrong: frames go to another machine and come back while their processes sleep" $PK handed $R 2 50
    b 2 "control, a process keeps the frames that its machine gave up, and another machine has them" env PK_KEEPSTALE=1 $PK handed $R 2 50
    for n in 1 4; do b 2 "control, a fork leaves the right to write, $n CPUs" env PK_NOCOW=1 $PK run $R $n -- reads 2 $SEED; done
    b 0 "the book finds nothing wrong: prepared processes have the pages of who takes them" $PK returns $R 4 8
    b 2 "control, what changed since a process was prepared is not looked for" env PK_UNCHANGED=1 $PK returns $R 4 6
    b 2 "control, a copy of a machine leaves the right to write" env PK_NOSHARE=1 $PK snap $R 4 20 50
    b 0 "the book finds nothing wrong: a machine at rest is copied beside one that runs" $PK copied $R 2 20
    b 2 "control, a copy leaves the right to write, and a machine at rest is copied beside it" env PK_NOSHARE=1 $PK copied $R 2 20
    b 0 "the book finds nothing wrong: every page comes late" $PK late $R 4 30 reads 10 $SEED
    b 2 "control, a page is mapped before its contents have come" env PK_COLDMAP=1 $PK late $R 4 30 reads 10 $SEED;;
model) command -v java > /dev/null && [ -d "${SNOWGLOB_VERIFY_TOOLS:-$HOME/.cache/snowglob-verify}/tlc/classes" ] || { skip "the model goes the way of our kernel: no TLC, see verify/tools.sh"; return; }
    # A second of `reads`, written down under the lock, and followed by the model. The controls are real faults that `reads` doesn't notice in this time.
    F=$(mktemp); way() { env "$1" PK_SECS=20 PK_PAGES="$F" $PK run $R 4 -- reads $2 7 > /dev/null 2>&1; }
    way A=1 1; t 0 "the model goes the way of our kernel" python3 -I ../../verify/pages/trace.py "$F"
    way PK_OLDREAD=1 4; h "control, old translations kept" python3 -I ../../verify/pages/trace.py "$F" --sections 100
    # Two CPUs must meet for this one, so it may take a few runs.
    for i in 1 2 3 4 5; do way PK_NOLIMBO=1 1; python3 -I ../../verify/pages/trace.py "$F" 2>&1 | grep -q "^WRONG" && break; done
    h "control, freed frames are used again at once" python3 -I ../../verify/pages/trace.py "$F"
    rm -f "$F";;
evil) t 0 "prepared processes go with their plan" $PK plans
    for m in file other; do t 0 "a page of a file is punched while its process sleeps, and its frame is somebody else's: $m" $PK run $R 2 -- punch 2000 $m; done
    t 0 "frames go to another machine and come back while their processes sleep" $PK handed $R 2 50
    t 0 "a copy does not see what its original writes on, beside a machine at rest" $PK copied $R 2 20
    t 0 "no confined process outlives ours" $PK orphans 100
    t 0 "free memory goes back to the host" $PK grow $R
    t 0 "nothing made from an unreadable page comes out" $PK unread $R
    for i in 1 2 3; do t 0 "the same where the machine rests before every timer, $i" env PK_REST=100 PK_LINGER=100 $PK unread $R; done
    for n in 1 4; do t 0 "every page comes late, while threads, copies and returns want it, $n CPUs" $PK late $R $n 30 reads 10 $SEED; done
    t 2 "control, a page is mapped before its contents have come" env PK_COLDMAP=1 $PK late $R 4 30 reads 10 $SEED
    for n in 1 4; do t 0 "wrecked processes are not handed on, $n CPUs" $PK heir $R $n; done
    for n in 1 4; do t 0 "a later machine finds no file of an ended one, $n CPUs" $PK estate $R $n; done
    t 0 "the same if our kernel leaves the file there: only the owner sees it" env PK_SPILL=1 $PK estate $R 4
    for n in 1 4; do t 0 "small writes to the output, $n CPUs" $PK output $R $n; done
    for n in 1 4; do t 0 "a guest that turned hostile is well after going back, $n CPUs" $PK relapse $R $n; done
    for p in 40 12; do t 0 "a guest that wants 200 processes where there are $p, and its neighbour" env PK_PLACES=$p $PK greedy $R 4; done
    t 0 "five machines that want 1,000 processes where the host has files for 440, and new ones beside them" env PK_NEW=1 $PK crowd $R 4 5 6436
    # 13 to 40 s, 20 runs on 4 CPUs.
    LIMIT=150 t 0 "the same if our kernel does not know the limit: no machine is lost" env PK_FILES=0 PK_NEW=1 $PK crowd $R 4 5 6436
    t 1 "control, our kernel panics when it has no files left" env PK_FILES=2 PK_NEW=1 $PK crowd $R 4 5 6436
    for n in 1 4; do t 0 "a sleeper whose pages were replaced more often than we remember, $n CPUs" $PK run $R $n -- behind; done
    for n in 1 4; do t 0 "arguments beyond the end of the addresses, $n CPUs" $PK run $R $n -- edges; done
    for n in 1 4; do t 0 "the open descriptor of all memory is out of reach, $n CPUs" $PK run $R $n -- frames; done
    t 0 "the calls for extended attributes exist" $PK run $R 4 -- xattr
    # Behind 1.3 GB of files, memory that programs gave back must be used again: at most 512 MB (131,072 pages) more than is in use.
    m=$(PK_SECS=35 $PK run $R 4 -- bloat 1300 20 2>&1 | sed -n 's/^memory: (\([0-9]*\), \([0-9]*\))/\2 \1/p'); echo "$m pages" > "$T"; m=$(echo $m | awk '{print $1-$2}')
    [ "${m:-0}" -gt 0 ] && [ $m -lt 131072 ]; say 0 $? "20 programs of 200 MB, one after the other, leave the host its memory: $m pages taken and not in use"
    t 0 "places of ended processes come back" $PK run $R 4 -- evil users
    # Judged by its steps (no step of 20 s), not by its whole time: on ubuntu-latest the 100 programs took 13 to more than 40 s.
    for n in 1 4; do LIMIT=150 t 0 "threads that wake each other for nothing, $n CPUs" env PK_HERD=1 $PK herd $R $n; done
    t 0 "the same with the FIFO as it should be" $PK herd $R 4
    for n in 1 4; do t 0 "what our kernel reads after a fork is new, $n CPUs" $PK run $R $n -- fresh stale; done
    for n in 1 4; do t 0 "all calls read what was last written, $n CPUs" $PK run $R $n -- reads 5 $SEED; done
    for n in 1 4; do t 0 "calls read what was written after all small blocks got new pages, $n CPUs" $PK run $R $n -- reads blocks 2; done
    # "ended after 0 returns": the container has an older reads, which does not know steps=. Run guest/setup.sh.
    for n in 1 4; do LIMIT=150 t 0 "the same with snapshots and returns, $n CPUs" $PK again $R $n $((n==1?30:60)) reads steps=60000 $SEED; done
    t 0 "new memory reads as zeroes and keeps what is written" $PK run $R 4 -- fresh 5
    for n in 1 4; do t 0 "large copies in steps, $n CPUs" $PK run $R $n -- steps; done
    for h in read write random sendfile copyrange; do ms=$($PK run $R 4 -- hog $h 2>&1 | sed -n 's/^longest under the lock, ms: [0-9]*=\([0-9]*\).*/\1/p'); echo "$ms ms" > "$T"
      [ "${ms:-999}" -lt 50 ]; say 0 $? "$h of 256 MB and more holds the lock for less than 50 ms at a time: ${ms:-none} ms"; done
    t 0 "pages come back when snapshots and machines go" $PK leak $R
    for n in 1 4; do t 0 "a tree of snapshots with prepared processes: nothing old after a return, $n CPUs" $PK returns $R $n 8; done
    for h in all long ours theirs trace freeze freeze2; do LIMIT=150 t 0 "the host stops us and lets us go on ($h): nobody dies, no call is done twice or left out" $PK pause $R 4 2 $h; done
    LIMIT=150 t 0 "the same on 1 CPU" $PK pause $R 1 2 all
    # With a run of 0.3 s that nothing can stop, planted (see `unwatch` in crates/crystal/src/kern.rs), a machine beside it, in the same process, waits for nothing.
    [ "$QUICK" ] || { PK_UNWATCHEACH=1 $PK harm $R 4 "bomb watched" > "$T" 2>&1; us=$(sed -n 's/.*worst us: .* \([0-9]*\)$/\1/p' "$T"); [ "${us:-999999}" -lt 100000 ]
      say 0 $? "a machine beside one with runs of 0.3 s: its longest step took ${us:-no} us"; }
    t 0 "a guest that repeats a stop call for ever harms only itself" $PK run $R 1 -- sh -c 'stuck & sleep 1; kill -9 $!; wait $!; [ $? = 137 ] && echo ok'
    for n in 1 4; do t 0 "the same, and the host ends processes that wait, $n CPUs" env PK_END=1 $PK returns $R $n 12; done
    for n in 1 4; do t 0 "control pages with anything in them, $n CPUs" $PK hostile $R $n $([ -n "$QUICK" ] && echo 200000 || echo 1000000) victim 2; done
    for l in ${QUICK:+100} ${QUICK:-0 100}; do [ $l = 1 ] && break; export PK_LAG=$l
    for m in unmap dontneed protect fork cow pool poolfork replace; do t 0 "lag $l $m" $PK run $R 4 -- evil $m; done
    for m in unmap dontneed fork pool; do t 0 "lag $l $m, all free pages back to the host at once" env PK_TRIM=1 $PK run $R 4 -- evil $m; done
    t 0 "lag $l the host replaces pages from its callback" $PK hostdrop $R 4
    t 0 "lag $l the same with read(2)" $PK hostdrop $R 4 hostread
    t 0 "lag $l a filter is asked for each read" $PK run $R 4 -- gate
    t 0 "lag $l a filter is asked for every call on a file that was open before it" $PK run $R 4 -- asked
    # Beside the same on this Linux, where /tmp must be a tmpfs: other file systems say other errors for a folder.
    if [ "$(id -u)" = 0 ]; then for s in 1 2 3; do unshare -m sh -c 'mount -t tmpfs x /mnt && cp "$0" /mnt/opened && mount -t tmpfs x /tmp && exec /mnt/opened random $1 20000' "$R/usr/local/bin/opened" $s$l < /dev/null > "$T.n" 2>&1
      $PK run $R 4 -- opened random $s$l 20000 2> /dev/null | grep "^seed" > "$T"; grep -q "^seed" "$T" && diff "$T.n" "$T" > /dev/null; say 0 $? "lag $l 20,000 random calls on opened files as on Linux: $(cat "$T")"; done; rm -f "$T.n"
    else skip "random calls on opened files: no root"; fi
    t 0 "lag $l children that share memory but not files" $PK run $R 4 -- vfork
    t 0 "lag $l no old contents, sizes or positions of opened files, raced" $PK run $R 4 -- opened race
    t 0 "lag $l the page of commands can't be written" $PK run $R 4 -- shared write
    t 0 "lag $l nothing of a closed file lies in the shared pages after a change of rights" $PK run $R 4 -- shared rights
    t 1 "lag $l scribble kills only the guest" $PK run $R 4 -- evil scribble
    ../../crates/dome/stub/build.sh "$T.elf"; a=$(objdump -d "$T.elf" | grep -m1 -w syscall | tr -d ' ' | cut -d: -f1); rm "$T.elf"
    t 1 "lag $l block at $a kills only the guest" $PK run $R 4 -- evil block $a; done; unset PK_LAG;;
snap) LIMIT=300 t 0 "a damaged record of a machine is refused, or it is a machine" $PK damage $R $([ -n "$QUICK" ] && echo 400 || echo 1500)
    t 2 "control, records taken without the check of what is in them" env PK_CREDULOUS=1 $PK damage $R 4
    for l in ${QUICK:+0} ${QUICK:-0 100}; do [ $l = 1 ] && break; for d in ${QUICK:-"" 1}; do for g in "mt 60" "replace 3" ${QUICK:-"pool 3" "poolfork 3" "fork 3"}; do [ "$g" = 1 ] && break; set -- $g
    [ $1 = mt ] && unset PK_GUEST || export PK_GUEST="/usr/local/bin/evil $1"
    PK_LAG=$l; export PK_LAG; [ -n "$d" ] && export PK_DROP=1 || unset PK_DROP
    t 0 "lag $l snapshots of $1${d:+, most dropped at once}" $PK snap $R 4 $2 100; done; done; done; unset PK_GUEST PK_LAG PK_DROP;;
control) t 2 "control, freed frames back to the host at once" env PK_TRIM=1 PK_NOLIMBO=1 $PK run $R 4 -- evil unmap
    t 2 "control, a machine goes on without a page that could not be read" env PK_READON=1 $PK unread $R
    t 2 "control, copies without stopping, at rest and not" env PK_TORN=1 $PK rest $R snap
    t 2 "control, machines that wake every second" env PK_HOLD=0 $PK rest $R ticks
    t 2 "control, the clock read as our vDSO once did: counter first, then the time that belongs to it" $PK rest $R clock old
    t 2 "control, CPUs whose counters differ, each thread with its own counter as we once did" env PK_SKEW=50 PK_NOCLAMP=1 $PK rest $R clock
    t 2 "control, CPUs whose counters differ, between processes, as we once did" env PK_SKEW=50 PK_NOCLAMP=1 $PK rest $R clock forks
    t 2 "control, a CPU that was not measured read as if it was" env PK_GROW=1 PK_SKEW=50 PK_UNGATED=1 $PK rest $R clock
    h "control, free memory is kept" env PK_NOTRIM=1 $PK grow $R
    t 2 "control, freed frames used at once" env PK_NOLIMBO=1 $PK run $R 4 -- evil unmap
    t 2 "control, a page of a file that moved is kept, and its frame is another file's" env PK_KEEPSTALE=1 $PK run $R 2 -- punch 2000 file
    t 2 "control, a process keeps the frames that its machine gave up, and another machine writes there" env PK_KEEPSTALE=1 $PK handed $R 2 50
    t 2 "control, a copy sees what its original writes on, beside a machine at rest" env PK_NOSHARE=1 $PK copied $R 2 20
    t 2 "control, the host callback without unmaps" env PK_NODONE=1 $PK hostdrop $R 4
    t 2 "control, read(2) sees files as they were at open" env PK_OLDFILE=1 $PK hostdrop $R 4 hostread
    t 2 "control, used processes for anybody" env PK_DIRTY=1 $PK heir $R 4
    t 2 "control, old translations kept after a fork" env PK_OLDREAD=1 $PK run $R 4 -- reads blocks 2
    for n in 1 4; do t 2 "control, our kernel writes to every page that it has read, $n CPUs" env PK_ALLWRITE=1 $PK run $R $n -- reads 2 $SEED; done
    t 2 "control, places not wiped" env PK_NOWIPE=1 $PK heir $R 4
    t 2 "control, output gathered for 100 ms" env PK_GATHER=100000 $PK output $R 1
    t 2 "control, output lost" env PK_LOSE=1 $PK output $R 4
    t 2 "control, places not wiped, files" env PK_NOWIPE=1 PK_SPILL=1 $PK estate $R 4
    t 2 "control, what changed since a snapshot is not looked for" env PK_UNCHANGED=1 $PK returns $R 4 6
    LIMIT=150 t 2 "control, a stop call that the host makes again counts as the end" env PK_ONCE=1 $PK pause $R 4 2 all
    t 2 "control, a process that the host ended before its first instruction counts as one that ran" env PK_UNSEEN=1 PK_END=1 $PK returns $R 4 6
    t 2 "control, going back in the same processes" env PK_KEEP=1 $PK relapse $R 4
    h "control, no limit on rounds under the lock" env PK_HERD=1 PK_ROUNDS=4000000000 $PK herd $R 4
    t 2 "control, pool taken away without claiming it" env PK_POOLTORN=1 $PK run $R 4 -- evil replace
    t 0 "a pool that was wiped gives out nothing of this program, of another process or of another machine" $PK whose $R 4
    PK_POOLTORN=1 PK_SECS=30 timeout 40 $PK run $R 4 -- /own/poolstale > "$T" 2>&1; grep -aq "^NO .* [1-9][0-9]* times its own memory again" "$T"; say 0 $? "control, nobody is told that the pool is gone: memory in use is given out again"
    t 2 "control, a filter is not asked" env PK_UNASKED=1 $PK run $R 4 -- gate
    t 2 "control, the same for every call" env PK_UNASKED=1 $PK run $R 4 -- asked
    t 2 "control, a file stays in the shared pages" env PK_SPILL=1 $PK run $R 4 -- shared rights
    t 2 "control, being too far behind taken for nothing happened" env PK_DEAF=1 $PK run $R 4 -- behind
    t 2 "control, the same for the race" env PK_OLDFILE=1 $PK run $R 4 -- opened race
    for n in 1 4; do t 2 "control, made ready from an old state, $n CPUs" env PK_REST=1 PK_HOLD=0 PK_OLDPLAN=1 $PK run $R $n -- naps 5; done
    t 2 "control, memory that is only looked at does not count" env PROCS=80 PK_WEIGHTLESS=1 $PK hoard $R 4 25 looks
    t 2 "control, copies without stopping" env PK_TORN=1 $PK snap $R 4 60 50
    # The book can't see this one: the copy is at rest, and has no process.
    for n in 1 4; do t 2 "control, a page that a copy has too is taken for ours, $n CPUs" env PK_SHAREDOWN=1 $PK snap $R $n 20 50; done;;
machines) for w in timers gone ticks snap early busy clock; do o=$(t 0 "machines that rest without threads: $w" $PK rest $R $w); echo "$o"; case $o in pass*) ;; *) bad=1
      # Order between two threads is all this asks, no number of ns. If it fails, was it us or this host? Its own clock, read by the same program, and the counter that we read.
      [ $w = clock ] && { echo "      this host: $($R/usr/local/bin/mono 2); $($R/usr/local/bin/mono 2 raw); $($R/usr/local/bin/mono 0.1 pairs); its clock is $(cat /sys/devices/system/clocksource/clocksource0/current_clocksource)"; };; esac; done
    # A host whose CPUs count differently, as one of CI's once did: each CPU less its offset, through the most that the machine read.
    t 0 "machines that rest without threads: the clock where CPUs count differently" env PK_SKEW=50 $PK rest $R clock
    t 0 "machines that rest without threads: the clock where CPUs count differently, between processes" env PK_SKEW=50 $PK rest $R clock forks
    t 0 "machines that rest without threads: the clock where the CPUs grow, and count differently" env PK_GROW=1 PK_SKEW=50 $PK rest $R clock
    # A process may write the word that the machine's processes share for their clock: no read takes what is far ahead.
    t 0 "machines that rest without threads: the clock while a thread writes its shared word" env PK_CLAMP=1 $PK rest $R clock tamper
    # A thread that was woken and does not run yet is no thread for the next one; and machines that compute may have all threads there are. Both waited for ever once.
    for e in PK_DROWSY=600 PK_CREW=1 PK_CREW=2; do t 0 "machines that compute leave room for others, $e" env $e $PK rest $R busy; done
    t 0 "time goes on while a sleeping machine is copied again and again" $PK rest $R still
    t 0 "200 machines made and dropped" $PK lives $R 200
    for n in 1 4; do for l in 0 100; do PK_REST=1 PK_HOLD=0 PK_LAG=$l timeout 60 $PK run $R $n -- naps 6 > "$T" 2>&1
        grep -aq "^ok naps" "$T" && [ "$(sed -n 's/.*early=\([0-9]*\).*/\1/p' "$T")" -gt 20 ]; say 0 $? "a process made ready before a timer has what is there now, $n CPUs, lag $l"; done; done
    t 0 "what no limit counted: files, names, queues" $PK hoard $R 4 6 truncate rewrite locks links symlinks empty holes sems shms msgs
    t 0 "what no limit counted: watches, sockets, pipes, threads" $PK hoard $R 4 6 watches events socks dgrams args threads groups pipes
    for k in single looks same; do p=80; [ $k = single ] && p=150; t 0 "the same with memory that is only looked at, $k" env PROCS=$p $PK hoard $R 4 25 $k; done
    for n in 1 4; do t 0 "a guest that never stops, while the watchdog falls asleep, $n CPUs" env PK_DOZE=300 $PK grip $R $n 60; done
    t 2 "control, the wake of the watchdog is lost" env PK_DOZE=300 PK_LOSTWAKE=1 $PK grip $R 4 60
    t 0 "a panic under the lock ends the process" $PK panics $R; t 2 "control, without the guard" env PK_NOGUARD=1 $PK panics $R
    t 0 "what a crashed CPU had given up is free with its machine" $PK crash $R; t 2 "control, nobody frees it" env PK_NOKEEP=1 $PK crash $R;;
# Postgres in many forks of one template: ../../arch/cicd/test.py, with the program in CI and the root in CI_ROOT, both made by ci.sh.
forks) CI=${CI:-../../arch/cicd/build/build/target/release/ci}; if [ -x "$CI" ] && [ -d "$CI_ROOT" ]; then D=$(mktemp -d)
      PYTHONDONTWRITEBYTECODE=1 python3 ${CI_TEST:-../../arch/cicd/test.py} "$CI" "$CI_ROOT" "$D/m" ${CI_FORKS:-2300} > "$D/out" 2>&1; grep -c "^[1-4]-.*: ok" "$D/out" | grep -qx 4 || bad=1
      sed -n 's/^\([1-4]-[a-z]*: ok\)/pass  forks, \1/p; s/^\([1-4]-[a-z]*: FAIL\)/FAIL  forks, \1/p' "$D/out"; [ "$(grep -c '^[1-4]-' "$D/out")" = 4 ] || { echo "FAIL  forks: test.py came to no end"; tail -3 "$D/out"; }; rm -rf "$D"
    else skip "forks: no program or no CI_ROOT"; fi;;
programs) export PK_SECS=30; r() { w=$1; n=$2; shift 2; o=$(timeout 40 "$@" 2>/dev/null); echo "$o" > "$T"; [ "$(echo "$o" | tail -1 | grep -c "$w")" = 1 ]; say 0 $? "$n: $(echo "$o" | tail -1 | cut -c1-60)"; }
    r "made 0" "make -j4" $PK run $R 4 -- sh -c 'rm -rf /tmp/w; cp -r /work /tmp/w; cd /tmp/w; make -j4 >/dev/null && ./prog >/dev/null; echo made $?'
    have() { docker inspect $1 >/dev/null 2>&1 || { skip "$2: no container $1"; return 1; }; }
    c() { echo /proc/$(docker inspect -f '{{.State.Pid}}' $1)/root; }
    have xpy pytest && r "^80 passed" pytest $PK run $(c xpy) 4 -- sh -c 'cd /work && exec python3 -m pytest -q -n 4 -p no:cacheprovider'
    have xpy OpenSSL && t 0 "OpenSSL's numbers in instances" $PK secrets $(c xpy)
    have xpy "OpenSSL's control" && t 2 "control, OpenSSL is not told of a new instance" env PK_SAMEID=1 $PK secrets $(c xpy)
    have xpg Postgres && PK_UID=70 r "^[0-9]* [0-9]*$" "Postgres, read and write per second" env PK_UID=70 $PK run $(c xpg) 4 -- /bench.sh 4 3;;
own) # The conformance session's programs (guest/own), which all end with 0 on Linux.
    o() { PK_SECS=30 timeout ${LIMIT:-40} $PK run $R $2 -- /own/$1 > "$T" 2>&1; }
    for n in 1 4; do t 0 "a program without memory for the books of its small mappings, $n CPUs" env PK_MB=64 $PK run $R $n -- /own/poolfull; done
    for p in append both clonefail cpu dents exitsig extreme fds files forks heir herd inotify loginuid lostsig nested nofd number pi pool poolrace poolstale regs remap setid shmexec shrink sigctx sigctx2 sigrace small state stopkill; do for n in 1 4; do o $p $n; grep -aq "^exit 0" "$T"; say 0 $? "as on Linux: $p, $n CPUs"; done; done
    o "heir full" 4; grep -aq "^exit 0" "$T" && grep -aq "^ok .*c==-1" "$T"; say 0 $? "a fork refused for lack of memory takes no number"
    # Without a second CPU nobody runs meanwhile.
    o told 4; grep -aq "^exit 0" "$T"; say 0 $? "a page that our kernel moves is seen by a thread that runs, 4 CPUs"
    # On two real CPUs the old page is seldom there for its million cycles: 1 round of 200, 165 on four. So only there may
    # it find nothing.
    if [ "$(nproc)" -lt 4 ]; then c=h; else c="t 2"; fi; $c "control, who runs is not told" env PK_UNTOLD=1 PK_SECS=30 $PK run $R 4 -- /own/told
    # Its race needs a second CPU, and on one it takes 62 s, also on Linux; on two of CI's 30 s, 8 here. So it may take its time while it does
    # something (PK_LONG), and hangs when no call comes for 30 s. Its control tells a stop while other threads still run.
    PK_LONG=600 LIMIT=620 o stopsoon 4; grep -aq "^exit 0" "$T"; say 0 $? "as on Linux: stopsoon, 4 CPUs"
    PK_EARLYSTOP=1 PK_LONG=600 LIMIT=620 o "stopsoon 400" 4; grep -aq "^NO .* [1-9][0-9]* of 400 stops were reported while a thread went on" "$T"; say 0 $? "control, a stop is told while other threads go on"
    PK_LOSTCHILD=50 PK_LONG=600 LIMIT=620 o "stopsoon 400" 4; ! grep -aq "^exit 0" "$T"; say 0 $? "control, a parent is not woken for its child's stop: $(grep -a "^exit\|^still" "$T" | head -1)"
    # What PK_LONG allows is no way to hang unseen: a program that computes for ever, and one that calls for ever.
    PK_SECS=3 PK_LONG=600 timeout 60 $PK run $R 4 -- bytes spin > "$T" 2>&1; grep -q "^still running after 3 s, .*none for 3 s" "$T"; say 0 $? "control, a program that hangs without a call is ended"
    PK_SECS=30 PK_LONG=3 timeout 60 $PK run $R 4 -- sh -c 'while :; do /bin/true; done' > "$T" 2>&1; grep -q "^still running after 3 s, .*none for 0 s" "$T"; say 0 $? "control, a program that calls for ever is ended"
    o execrace 4; grep -aq "^exit 0" "$T"; say 0 $? "as on Linux: execrace, 4 CPUs"
    # On 1 CPU our timers are too coarse for its bounds: 200 ms of a 2 ms timer often give fewer than 40 signals instead of 100.
    o timers 4; grep -aq "^exit 0" "$T"; say 0 $? "as on Linux: timers, 4 CPUs"
    # Open: a stack limit that is lowered while the program runs.
    for n in 1 4; do o limits $n; [ "$(grep -ac "^NO" "$T")" = 1 ] && grep -aq "^NO.*stk: status 0" "$T"; say 0 $? "as on Linux: limits but for the stack's, $n CPUs"; done;;
caps) t 0 "what popular images need (guest/fixes.c)" $PK run $R 4 -- sh -c 'cd $(mktemp -d) && /usr/local/bin/fixes'
    t 0 "what lies above the guest's addresses stays out of reach" $PK run $R 4 -- fixes wall
    $PK run $R 4 -- sh -c 'cd $(mktemp -d) && notes $PWD' 2>&1 | sed '/^exit /,$d;/^$/,$d' > "$T"; diff "$T" guest/notes.txt > "$T.d"; say 0 $? "inotify tells what Linux tells, $(wc -l < guest/notes.txt) lines"
    t 0 "the stack is as large as it was used" $PK run $R 1 -- stack
    $PK run $R 4 -- futex same 2>/dev/null > "$T"; diff "$T" guest/futex.txt > "$T.d"; say 0 $? "futex calls answer as on Linux, $(wc -l < guest/futex.txt) lines"
    for k in race filter; do for n in 1 4; do t 0 "futex $k, $n CPUs: no wake is lost, and a filter sees every call" $PK run $R $n -- futex $k 6; done; done
    for n in 1 4; do PK_SECS=30 $PK run $R $n -- caps all 2>/dev/null | cat > "$T"; diff "$T" ../../crates/crystal/tests/guest/caps.txt > "$T.d"; c=$?; mv "$T.d" "$T"
    say 0 $c "capabilities as on Linux, $n CPUs"; done;;
spaces) # Namespaces. Numbers of processes and users in every call, from one and from two namespaces down, against what Linux said; then the Chromium session's suite, live against this Linux.
    # Its processes sleep rather than wait for each other: on a busy machine a line comes earlier or later, on Linux too (53 of 3,639 runs). The same lines in another order may try again.
    for n in 1 4; do for d in 1 2; do for i in 1 2 3; do $PK run $R $n -- nsnum $d 2>/dev/null | sed 's#/proc/[0-9]\{3,\}/#/proc/N/#; s#from pid [0-9]\{3,\}#from pid N#; /^== depth/d; /^$/d' > "$T"; diff guest/nsnum.txt "$T" > "$T.d"; c=$?; [ $c = 1 ] && [ "$(sort "$T")" = "$(sort guest/nsnum.txt)" ] || break; done; mv "$T.d" "$T"; say 0 $c "numbers in namespaces, $d deep, $n CPUs: $(wc -l < guest/nsnum.txt) lines as on Linux"; done; done
    if B=$(command -v bwrap); then S=$(mktemp -d); SEEDS=${QUICK:+300} ROOT=$S/root sh guest/spaces/run.sh $PK $S $B > "$T" 2>&1; grep "^pass\|^FAIL" "$T"; grep -q "ALL AS EXPECTED" "$T"; say 0 $? "namespaces, mounts and chroot, $(grep -c ^pass "$T") tests"
    else skip "spaces: no bwrap"; fi;;
trace) # Guests that trace each other. Every check holds on Linux too (guest/trace.c, guest/calls.c); `ours` and `busy` are for us alone.
    for n in 1 4; do for p in "trace 19" "calls 20" "calls_ours 3"; do set -- $p; PK_SECS=60 timeout 90 $PK run $R $n -- $(echo $1 | tr _ ' ') > "$T" 2>&1; [ "$(grep -c '^ok  ' "$T")" = $2 ] && ! grep -q ^FAIL "$T"; say 0 $? "tracing as on Linux: $1, $2 checks, $n CPUs"; done
      t 0 "threads that are traced and killed, $n CPUs" $PK run $R $n -- calls busy 5; done
    for l in 0 100; do PK_LAG=$l PK_GUEST="calls busy 4" t 0 "lag $l snapshots while threads are traced" $PK snap $R 4 3 60; done;;
sockets) # As on Linux: what it said is in sockets/*.want. The random sequences run natively beside ours, in a network of their own, which needs root.
    W=$(mktemp -d); L=$W/root; Q=$(readlink -f $PK); WORK=$W sockets/check.sh $Q > "$T" 2>&1; sed -n 's/^ok     /pass /p; s/^DIFFER /FAIL  /p' "$T"; [ "$(grep -c "^ok" "$T")" -ge 13 ] && ! grep -q "^DIFFER" "$T"; say 0 $? "sockets, $(grep -c "^ok" "$T") tests (14, or 13 without musl-gcc)"
    # Controls: what the switch takes away must show as other lines than Linux's, from a program that still comes to its end.
    lines() { w=$1; n=$2; shift 2; PK_SECS=40 "$@" > "$T.g" 2>/dev/null; d=$(diff "$w" "$T.g" | grep -c "^[<>].*$MARK"); [ $d -gt 0 ] && [ $(wc -l < "$T.g") = $(wc -l < "$w") ]; say 0 $? "$n: $d lines not as on Linux"; }
    MARK="ok$" lines sockets/ports.want "control, a port is shared with whoever asks" env PK_ANYUSER=1 $Q run $L 2 -- /bin/ports
    MARK="" lines sockets/ports.want "control, all networks are one" env PK_ANYNET=1 $Q run $L 2 -- /bin/ports
    MARK="here:.*" lines sockets/groups.want "control, a group is heard in all networks" env PK_ANYNET=1 $Q run $L 2 -- /bin/groups
    MARK=asleep lines sockets/seqs.want "control, one wake-up of 10 is lost" env PK_SECS=200 PK_LOSTWAKE=10 $Q run $L 1 -- /bin/seq /in/seqs 5
    # Only the 40th, of about 50: what shows once must fail, too.
    MARK=asleep lines sockets/seqs.want "control, a single wake-up is lost" env PK_SECS=200 PK_LOSTWAKE=40 $Q run $L 1 -- /bin/seq /in/seqs 5
    t 1 "control, queues cost nothing" env PK_UNCOUNTED=1 $Q held $L 64 /bin/flood 2
    PK_NOLEAST=1 PK_MB=64 PK_SECS=20 $Q run $L 2 -- /bin/press > "$T" 2>&1; grep -q "^hog" "$T" && ! grep -q "ok all went on" "$T"; say 0 $? "control, a queue gets nothing when the share is used up: the others wait for ever"
    o=$(PK_SECS=60 $Q stored $L /bin/keep 2>/dev/null); echo "$o" | grep -q "^ok stored"; say 0 $? "full sockets in copies and stored machines: $(echo "$o" | tail -1)"
    if [ "$(id -u)" = 0 ]; then n=20000; [ "$QUICK" ] && n=3000; WORK=$W PK=$Q python3 -I sockets/seq.py $SEED $n -j 2 > "$T" 2>&1; grep -q "sequences, 0 differ" "$T"; say 0 $? "random sequences: $(head -1 "$T")"
    PK_LOSTWAKE=2 WORK=$W PK=$Q python3 -I sockets/seq.py 1 150 -j 2 -k wait -m 1 > "$T" 2>&1; ! grep -q "sequences, 0 differ" "$T" && grep -q asleep "$T"; say 0 $? "control, every second wake-up is lost: $(head -1 "$T")"
    # What Linux says in fewer than 1 of 50 runs, said here each time: each of these has to be found, none excused.
    SEQ_LATE=1 WORK=$W PK=$Q python3 -I sockets/seq.py 1 40 -j 2 -k wait -m 1 > "$T" 2>&1; grep -q "poll after send: 5/4" "$T" && ! grep -q "Linux says both" "$T"; say 0 $? "control, an answer that Linux gives rarely: $(head -1 "$T")"
    else skip "random sequences: no root"; fi; rm -rf "$W" "$T.g";;
*) skip "$part: there is no such part (quick comes first, and runs them all)";;
esac; }
par_parts=''; ser_parts=''; par_count=0
if [ "$PARALLEL" = 1 ]; then
  for part in "$@"; do
    case $part in
      book|model|snap|caps|trace|sockets) par_parts="$par_parts $part"; par_count=$((par_count + 1)) ;;
      *) ser_parts="$ser_parts $part" ;;
    esac
  done
fi
if [ "$PARALLEL" = 1 ] && [ "$par_count" -ge 2 ]; then
  SLOTS=$((NCPUS / 4)); [ "$SLOTS" -ge 2 ] || SLOTS=2
  PDIR=$(mktemp -d); active=''; active_n=0; idx=0
  trap 'for entry in $active; do kill "${entry#*:}" 2>/dev/null || true; done; wait 2>/dev/null || true; rm -rf "$PDIR" "$T" "$T.d" "$T.g" "$T.elf"; exit 130' INT TERM
  wait_one() {
    while :; do
      new_active=''; reaped=0
      for entry in $active; do
        e_idx=${entry%:*}; e_pid=${entry#*:}
        if [ -f "$PDIR/$e_idx.done" ]; then
          wait "$e_pid" 2>/dev/null || true
          active_n=$((active_n - 1)); reaped=1
        else
          new_active="$new_active $entry"
        fi
      done
      active=$new_active
      [ "$reaped" = 1 ] && return
      sleep 0.2
    done
  }
  for part in $par_parts; do
    while [ "$active_n" -ge "$SLOTS" ]; do wait_one; done
    idx=$((idx + 1))
    (
      T=$(mktemp); bad=0; missing=''
      trap 'rm -f "$T" "$T.d" "$T.g" "$T.elf"; : > "'"$PDIR/$idx"'.done"' EXIT
      run_part "$part" > "$PDIR/$idx.log" 2>&1
      printf '%s\n' "$bad" > "$PDIR/$idx.rc"
      printf '%s' "$missing" > "$PDIR/$idx.miss"
    ) &
    active="$active $idx:$!"; active_n=$((active_n + 1))
  done
  while [ "$active_n" -gt 0 ]; do wait_one; done
  trap - INT TERM
  i=1
  while [ "$i" -le "$idx" ]; do
    cat "$PDIR/$i.log"
    [ "$(cat "$PDIR/$i.rc" 2>/dev/null || echo 1)" = 0 ] || bad=1
    if [ -s "$PDIR/$i.miss" ]; then
      missing="$missing$(cat "$PDIR/$i.miss")"
    fi
    i=$((i + 1))
  done
  rm -rf "$PDIR"
  for part in $ser_parts; do run_part "$part"; done
else
  for part in "$@"; do run_part "$part"; done
fi
rm -f "$T" "$T.d" "$T.g" "$T.elf"; echo "$missing"; [ $bad = 0 ] && echo "ALL AS EXPECTED" || { echo "SOMETHING FAILED"; exit 1; }
