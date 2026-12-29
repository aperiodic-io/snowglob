# subshells, command substitution, variable scope, nested quoting, exit codes
a=1; (a=2; echo "in $a"); echo "out $a"
b=$(echo one; echo two; echo); echo "[$b]"
echo "$(echo "$(echo "deep $(echo er)")")"
c=$(exit 5); echo "status $?"
d=`echo back\`echo tick\``; echo "$d"
(cd /; pwd); pwd
(exit 3) || echo "failed with $?"
f() { local a=local; echo "$a"; return 4; }; f; echo "$? $a"
g() { a=changed; }; g; echo "$a"
$(echo echo expanded words)
{ a=group; }; echo "$a"
(umask 077; umask); umask
eval 'echo "eval $a"'
n=0; while [ $n -lt 200 ]; do n=$((n + $(echo 1))); done; echo $n
echo "$(seq 1 2000)" | wc -c
