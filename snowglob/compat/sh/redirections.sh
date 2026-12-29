# redirections: append, clobber, descriptors, swapping, read-write, missing files, /dev/fd
echo one > f; echo two >> f; cat f
echo x > f; cat < f
{ echo out; echo err >&2; } > o 2> e; cat o; cat e
{ echo out; echo err >&2; } > both 2>&1; cat both
{ echo out; echo err >&2; } 2>&1 >/dev/null | cat
exec 5> five; echo to-five >&5; exec 5>&-; cat five
(echo closed >&5) 2>/dev/null; echo "status $?"
exec 6< f; read -r l <&6; echo "$l"; exec 6<&-
echo abcdef > rw; exec 7<> rw; printf XY >&7; read -r rest <&7; echo "$rest"; exec 7>&-; cat rw
cat < missing 2>/dev/null; echo $?
set -C; (echo no > f) 2>/dev/null; echo "noclobber $?"; echo yes >| f; cat f; set +C
: > empty; wc -c < empty
echo swap 3>&1 1>&2 2>&3 | cat
{ echo a >&3; echo b >&4; } 3> t3 4> t4; cat t4 t3
echo via-fd | cat /dev/fd/0
echo stdout > /dev/stdout
for i in 1 2 3; do echo $i; done > loop; tr '\n' , < loop; echo
echo full > /dev/full; echo $?
