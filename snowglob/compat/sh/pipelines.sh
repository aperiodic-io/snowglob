# pipelines: exit status, pipefail, long chains, early exit of the reader, large data
echo hello | cat | tr a-z A-Z
true | false; echo "last wins: $?"
false | true; echo "last wins: $?"
set -o pipefail; false | true; echo "pipefail: $?"; set +o pipefail
! true; echo "negated: $?"
seq 1 1000 | cat | cat | cat | cat | cat | wc -l
seq 1 100000 | md5sum
yes | head -n 3
dd if=/dev/zero bs=65536 count=64 2>/dev/null | tr '\0' x | wc -c
printf 'b\na\nc\n' | while read -r l; do echo "got $l"; done
x=outer; echo inner | read -r x; echo "x is $x"
{ echo out; echo err >&2; } 2>&1 | sort
seq 5 | { read -r a; read -r b; echo "$a $b"; cat; } | tr '\n' ' '; echo
(exit 7) | cat; echo $?
