# scripts as programs: shebang, arguments, sourcing, exec, nested interpreters, PATH lookup, long input
cat > s.sh <<'EOF'
#!/bin/sh
echo "$0 $# $1"
exit 12
EOF
./s.sh 2>/dev/null; echo "not executable: $?"; chmod +x s.sh; ./s.sh "a b"; echo $?; PATH=$PWD:$PATH; s.sh x; sh s.sh y; echo 'v=sourced; return 3' > lib; . ./lib; echo "$? $v"; sh -c 'exec echo replaced; echo no'; (exec 3> f3; echo via exec >&3); cat f3; exec 9< s.sh; head -n 1 <&9
printf '#!/bin/busybox awk -f\nBEGIN { print "awk script", ARGC }\n' > a.awk; chmod +x a.awk; ./a.awk 1 2; printf 'echo no shebang $1\n' > n.sh; chmod +x n.sh; ./n.sh arg; printf '#!/no/such/interp\n' > bad; chmod +x bad; ./bad 2>/dev/null; echo $?
i=0; while [ $i -lt 50 ]; do sh -c 'exit $(($1 % 7))' x $i || r="$r$?"; i=$((i + 1)); done; echo $r; big=$(seq -s ' ' 1 20000); echo "$big" | wc -c; /bin/echo $big | wc -w; sh -c 'echo $#' x $big; h=$(head -c 200000 /dev/zero | tr '\0' a); /bin/echo "$h" 2>/dev/null | wc -c; echo "argument over 128 KiB fails: $(/bin/echo "$h" > /dev/null 2>&1; echo $?)"
rm -f cnt; f() { echo $1 >> cnt; [ $1 -gt 0 ] && sh -c ". ./fn; f $(($1 - 1))"; }; echo 'f() { echo $1 >> cnt; if [ $1 -gt 0 ]; then sh -c ". ./fn; f $(($1 - 1))"; fi; }' > fn; f 20; wc -l < cnt; vi --help > /dev/null 2>&1; echo $?; find /bin -type l | wc -l | awk '{ print ($1 > 50) }'
