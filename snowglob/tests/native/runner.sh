#!/bin/sh
# runner.sh LOG [all|quick|PART...]: is this output of `test.sh` good enough on the CI runners (2 CPUs, Linux 7.3)? Every other machine wants ALL AS EXPECTED.
# What can't be judged there is named here, by title and with its reason, and is said in each run. Everything else has to pass. Exit 0: good; 1: failed; 2: some selected part could only say NOT RUN here, so the runner judged nothing of it (the queue runs it).
log=${1:?the output of test.sh}; [ $# -gt 0 ] && shift
while [ $# -gt 0 ]; do
  case $1 in
    quick|--parallel) shift ;;
    *) break ;;
  esac
done
known='control, freed frames back to the host at once|control, freed frames used at once' # 2 CPUs: the planted fault isn't met in 3 s. So "evil unmap" proves less there.
known="$known|bwrap --unshare-all, [14] CPUs|the devices of a new network namespace, [14] CPUs"   # the runner's kernel has a tunnel device in each new network
known="$known|seals, MADV_DONTFORK, CLONE_FILES, [14] CPUs|socket options of (root|an ordinary user)" # Linux 7.3 answers differently from 6.18, which we follow
known="$known|namespaces, mounts and chroot, [0-9]+ tests"  # the sum of the part that holds the four above; its other lines are judged one by one
known="$known|random sequences"                             # bind and connect with a foreign family: another errno since Linux 7
known="$known|control, a fork leaves the right to write, [14] CPUs" # guests built with glibc 2.43 end before the book looks (KNOWN_ISSUES.md)
grep -qE '^(ALL AS EXPECTED|SOMETHING FAILED)' "$log" || { echo "test.sh came to no end"; exit 1; }
passed=$(grep -c '^pass' "$log"); few=$(grep -c '^FEW' "$log"); bad=0; unjudged=''
if [ $# -eq 0 ] || { [ $# -eq 1 ] && [ "$1" = all ]; }; then
  [ "$passed" -ge 300 ] || { echo "only $passed lines passed; on 26 December 2026 it was 326"; bad=1; }
else
  # Part by part, from the line `part NAME` that test.sh writes before each: one part's surplus covers no other. At least one line has
  # to pass in each, also where nothing of it can run here (model, forks): then this runner can't judge the change.
  for p in "$@"; do
    case $p in
      book) min=8 ;; model) min=1 ;; evil) min=70 ;; snap) min=3 ;; control) min=25 ;; machines) min=22 ;; forks) min=1 ;;
      programs) min=4 ;; own) min=60 ;; caps) min=9 ;; spaces) min=10 ;; trace) min=8 ;; sockets) min=18 ;;
      *) echo "runner.sh: unknown part: $p"; exit 1 ;;
    esac
    grep -qx "part $p" "$log" || { echo "part $p: not in the log"; bad=1; continue; }
    n=$(awk -v p="part $p" '/^part / { on = ($0 == p) } on && /^pass/ { n++ } END { print n + 0 }' "$log")
    # Nothing passed, and the part said why it couldn't run here: not judged, which is neither a pass nor a failure (exit 2 below).
    why=$(awk -v p="part $p" '/^part / { on = ($0 == p) } on && /^NOT RUN/ { sub(/^NOT RUN +/, ""); print; exit }' "$log")
    if [ "$n" = 0 ] && [ -n "$why" ]; then echo "part $p: NOT RUN here ($why)"; unjudged="$unjudged $p"; continue; fi
    [ "$n" -ge "$min" ] || { echo "part $p: only $n lines passed, at least $min"; bad=1; }
  done
fi
[ "$few" -le 5 ] || { echo "$few lines saw too little"; bad=1; }
grep -E "^FAIL  ($known):?" "$log" | sort -u | sed 's/^FAIL/not judged on this runner/'; grep '^FEW' "$log"
if grep '^FAIL' "$log" | grep -vE "^FAIL  ($known)"; then bad=1; fi
if grep '^NOT RUN' "$log" | sort -u | grep -vE 'forks: no program|no TLC'; then bad=1; fi
[ $bad = 0 ] || { echo "hostile programs: FAILED"; exit 1; }
# Skipped aloud, not passed (CONTRIBUTING.md): the queue runs these parts on its own machine.
[ -z "$unjudged" ] || { echo "hostile programs: NOT JUDGED here:$unjudged (the queue runs them where they can run); $passed passed"; exit 2; }
echo "hostile programs: $passed passed, $few saw too little"
