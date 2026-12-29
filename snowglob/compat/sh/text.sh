# text applets: sed, awk, grep, sort, cut, tr, uniq, join-like work, diff, od, head and tail
printf 'pear 3\napple 10\nfig 7\napple 2\n' > t
sort t; sort -k2,2n t; sort -u -k1,1 t; sort -r t | head -n 1; cut -d' ' -f1 t | sort | uniq -c | sort -rn | sed 's/^ *//'
sed -n '2p;$p' t; sed 's/\([a-z]*\) \([0-9]*\)/\2 \1/' t; sed -e '/fig/d' -e 's/a/A/g' t; sed -i 's/pear/PEAR/' t; head -n1 t; sed '2,3!d;=' t; echo aXbXc | sed 's/X/\n/2'
awk '{ s[$1] += $2; n++ } END { for (k in s) print k, s[k]; print NR, n }' t | sort; awk -F: '$3 == 0 { print $1 }' /etc/passwd; awk 'BEGIN { printf "%.3f %d %s %5.2e\n", 3.14159, 42.9, substr("hello", 2, 3), 12345.678; print length("abc"), index("hello", "l"), toupper("up"), 2^10, 7 % 3; x = "a b c"; print split(x, a), a[3]; gsub(/b/, "X", x); print x; print 0.1 + 0.2, 1e6, 1e20, 100000 * 100000 }'
grep -c apple t; grep -v apple t; grep -n fig t; grep -E '^(fig|PEAR)' t; grep -o '[0-9]*' t | tr '\n' ' '; echo; grep -i pear t; grep -q nothing t; echo $?; grep x missing 2>/dev/null; echo $?; printf 'a.b\naxb\n' | grep -F a.b
seq 1 20 > n; head -n 2 n; tail -n 2 n; tail -n +19 n; head -c 5 n; tail -c 3 n; tr -d '\n' < n; echo; echo aabbcc | tr -s a-c; echo hello | tr 'a-y' 'b-z'; echo abc | rev; tac n | head -n 1; paste -d, n n | head -n 2; nl -ba n | head -n 1; fold -w 4 n | head -n 1; echo a,b,c | cut -d, -f2-
printf 'a\nb\nc\n' > x; printf 'a\nB\nc\nd\n' > y; diff x y; echo $?; diff -u x y | tail -n +3; cmp x y; comm x x; printf '\001\377AZ' | od -An -tx1; printf 'hexdump me' | hexdump -C; echo test | xxd; printf 'a b\nc\n' | xargs -n 1 echo arg; printf 'x\0y z\0' | xargs -0 -n 1 echo; wc x y; expand -t 4 <<EOF
	tab
EOF
echo 'a b' | tee copy | cat; cat copy; printf '3\n1\n2\n' | sort -c 2>/dev/null; echo $?; expr 3 + 4 \* 2; expr length hello; echo '2^64; scale=5; 10/3' | bc; echo '5 6 + p' | dc; basename /a/b.c .c; dirname /a/b/c; seq -w 8 10; seq 1 0.5 2; factor 1234567890; date -u -d @86400 '+%Y-%m-%d %H:%M:%S %a'
