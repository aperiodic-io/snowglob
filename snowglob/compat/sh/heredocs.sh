# here-documents: expansion, quoting, tabs, nesting, large bodies
v=value
cat <<EOF
plain $v $(echo sub) $((2 * 21)) \$v
EOF
cat <<'EOF'
quoted $v $(echo sub) \$v
EOF
cat <<-EOF
	tabs removed
	  spaces kept
	EOF
cat <<A; cat <<B
first
A
second
B
while read -r l; do echo "line: $l"; done <<EOF
1
2
EOF
f() { cat <<EOF
in function $1
EOF
}
f arg
sh <<'EOF'
echo "script from stdin"
read x
this line is data
echo "x=$x"
EOF
big=$(seq 1 30000)
wc -c <<EOF
$big
EOF
cat <<EOF | tr a-z A-Z
piped
EOF
