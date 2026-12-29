# shell language: parameter expansion, arithmetic, case, functions, loops, IFS, globbing, getopts
p=/usr/local/lib/libfoo.so.1.2; echo "${p##*/} ${p%/*} ${p%%.*} ${p#*/usr} ${#p}"
unset u; echo "${u:-default} ${u-unset} [${u:+alt}]"; echo "${u:=assigned} $u"
(: "${nope:?message}") 2>/dev/null; echo "status $?"
s="hello world"; echo "${s/world/there} ${s//o/0} ${s:6} ${s:0:5}"
echo $((7 / 2)) $((-7 / 2)) $((7 % 3)) $((1 << 40)) $((0x1f)) $((010)) $((3 > 2 && 1)) $((5 ? 6 : 7))
i=5; echo $((i++)) $((++i)) $i $((i *= 2)); echo $((9223372036854775807 + 1))
case foo.tar.gz in *.zip) echo zip;; *.tar.*|*.tgz) echo tar;; esac
case x in [a-m]) echo low;; [!a-m]) echo high;; esac
set -- a "b c" d; echo $#; for x in "$@"; do echo "[$x]"; done; for x in $*; do echo -n "<$x>"; done; echo; shift 2; echo "$1 $#"
IFS=:; set -- $(echo a:b::c); echo $# "$3"; echo "$*"; unset IFS
touch g1 g2 g3 .hidden 'sp ace'; echo g*; echo g[13]; echo ?1; echo none*; for f in *; do echo "[$f]"; done; echo .h*
while getopts ab:c o -a -b val -c rest; do echo "opt $o ${OPTARG-}"; done
n=0; until [ $n -eq 3 ]; do n=$((n + 1)); [ $n -eq 2 ] && continue; echo $n; done; for x in 1 2 3 4; do [ $x = 3 ] && break; done; echo $x
[ -f g1 ] && [ ! -d g1 ] && [ -d . ] && [ a != b ] && [ 3 -gt 2 ] && [ -z "" ] && echo tests
[[ abc == a* && abc =~ ^a.c$ ]] && echo double
fact() { [ $1 -le 1 ] && echo 1 || echo $(($1 * $(fact $(($1 - 1))))); }; fact 10
set -e; (false; echo no) || echo "errexit off in ||"; set +e; sh -ec 'false; echo no'; echo $?
sh -uc 'echo $undefined' 2>/dev/null; echo "nounset $?"; readonly r=1; (r=2) 2>/dev/null; echo "readonly $?"
printf '%s|%5d|%-5s|%05.1f|%x|%c|%%\n' str 42 ab 3.14159 255 z; printf '%b' 'tab\tnl\n'; echo -e 'a\x41\0102'; type cd | head -1; command -v sh; nosuchcommand 2>/dev/null; echo $?; ./g1 2>/dev/null; echo $?
