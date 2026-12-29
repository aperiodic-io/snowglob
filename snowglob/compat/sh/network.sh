# loopback networking with applets: nc as client, server and inetd, wget, /etc/hosts
nc -l -p 5001 > got &
until echo "over tcp" | nc -w 2 127.0.0.1 5001 2>/dev/null; do sleep 0.05; done; wait; cat got
# a small web server: one shell per connection
mkdir www; echo '<p>page</p>' > www/index.html; seq 1 20000 > www/big
cat > serve <<'END'
read -r method path version
while read -r h && [ "$h" != "$(printf '\r')" ]; do :; done
f=www$path; [ -d "$f" ] && f=$f/index.html
if [ -f "$f" ]; then printf 'HTTP/1.0 200 OK\r\nContent-Length: %d\r\n\r\n' $(wc -c < "$f"); cat "$f"
else printf 'HTTP/1.0 404 Not Found\r\n\r\n'; fi
END
nc -lk -p 8080 -e /bin/sh serve & h=$!
until wget -q -O first http://127.0.0.1:8080/ 2>/dev/null; do sleep 0.05; done; cat first
wget -q -O - http://127.0.0.1:8080/big | md5sum; md5sum < www/big
wget -q -O - http://127.0.0.1:8080/missing 2>/dev/null; echo "missing: $?"
p=; for i in 1 2 3 4 5 6; do wget -q -O out$i http://127.0.0.1:8080/big & p="$p $!"; done; wait $p
for i in 1 2 3 4 5 6; do cmp out$i www/big && echo "parallel $i ok"; done
echo '127.0.0.1 my.test' >> /etc/hosts; wget -q -O - http://my.test:8080/
kill $h; wait $h; echo "server $?"
wget -q -O - http://127.0.0.1:8080/ 2>/dev/null; echo "refused: $?"
nc -w 1 127.0.0.1 9 < /dev/null 2>/dev/null; echo "refused: $?"
ping -c 1 -W 1 my.test > ping.txt 2>&1; echo "ping $?"; grep -c '1 packets received' ping.txt
