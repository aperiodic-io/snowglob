# A build loop as a shell sees it: many short-lived processes, small files, pipes. 20 "compilation units", one "link".
set -e
d=${TMPDIR:-/tmp}/b.$$; mkdir -p "$d"; cd "$d"
echo start
i=0
while [ $i -lt 20 ]; do
  { echo "int f$i(int x) {"; j=0; while [ $j -lt 20 ]; do echo "  x += $((i * j + 7));"; j=$((j + 1)); done; echo "  return x; }"; } > u$i.c
  sed -e 's/x +=/x = x +/' u$i.c | tr -s ' ' > u$i.i
  grep -c 'x = x' u$i.i > u$i.n
  awk '{ n += length($0) } END { print n }' u$i.i >> u$i.n
  cksum < u$i.i > u$i.tmp; mv u$i.tmp u$i.o
  [ u$i.o -nt u$i.c ] || touch u$i.o
  i=$((i + 1))
done
cat u*.o u*.n | sort | cksum
cd /; rm -r "$d"
echo done
