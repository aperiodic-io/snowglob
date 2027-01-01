#!/bin/sh
# real.sh [PK]: Kong (shared ports) and Mosquitto (ends when asked) from their images, nginx with a master and two workers (which it
# starts only when FIOASYNC on their socket pairs succeeds, issue #221), and a file over HTTP/3 from Caddy to a client in Python (h3.py),
# natively and in snowglob. Needs Docker.
# Starts containers called sockets-kong, sockets-mq, sockets-ng and sockets-h3 and removes them. The Python here must be of the version of the image (PYIMG): pip fetches for it.
P=$(readlink -f "${1:-$(dirname "$0")/../../../target/release/pk}"); cd "$(dirname "$0")"; I=${IMAGES:-mirror.gcr.io/library}
docker run -d --name sockets-kong --entrypoint sleep $I/kong:3 1000 >/dev/null; docker run -d --name sockets-mq $I/eclipse-mosquitto:2 sleep 1000 >/dev/null
docker run -d --name sockets-ng --entrypoint sleep $I/nginx:1 1000 >/dev/null
V=$(python3 -c 'import sys; print("%d.%d" % sys.version_info[:2])'); docker run -d --name sockets-h3 ${PYIMG:-$I/python:$V-slim} sleep 1000 >/dev/null; q=$(mktemp -d); python3 -m pip install -q --only-binary :all: --target $q/libs aioquic 2>/dev/null
c=$(docker create $I/caddy:2); docker cp -q $c:/usr/bin/caddy $q/caddy; docker rm $c >/dev/null; chmod 755 $q; cp h3.py $q/; docker cp -q $q sockets-h3:/q; rm -rf $q; docker exec -i sockets-h3 sh -c 'cat > /tmp/t.sh; chmod -R a+rX /q' <<'X'
export XDG_DATA_HOME=/tmp/x XDG_CONFIG_HOME=/tmp/x
python /q/h3.py; V4=1 python /q/h3.py
X
docker exec -i sockets-kong sh -c 'cat > /tmp/t.sh' <<'X'
export KONG_DATABASE=off KONG_PREFIX=/tmp/kong KONG_NGINX_WORKER_PROCESSES=2 KONG_PROXY_ACCESS_LOG=/dev/null KONG_ADMIN_LISTEN="127.0.0.1:8001 reuseport backlog=16384" KONG_PROXY_LISTEN="127.0.0.1:8000 reuseport backlog=16384"
kong start --v 2>&1 | tail -12; perl -MIO::Socket::INET -e 'for(8000,8001){$s=IO::Socket::INET->new("127.0.0.1:$_");print $s "GET / HTTP/1.0\r\n\r\n";$l=<$s>;print "$_ $l"}'; kong stop 2>&1 | tail -1
X
docker exec -i sockets-ng sh -c 'cat > /tmp/t.sh' <<'X'
mkdir -p /tmp/ng; T=/tmp/ng
printf 'master_process on; worker_processes 2; error_log %s/err.log info; pid %s/pid; events { worker_connections 64; }
http { access_log off; client_body_temp_path %s; proxy_temp_path %s; fastcgi_temp_path %s; uwsgi_temp_path %s; scgi_temp_path %s;
server { listen 127.0.0.1:8080; location / { return 200 "hi\\n"; } } }\n' $T $T $T $T $T $T $T > $T/n.conf
nginx -c $T/n.conf; sleep 2
timeout 5 perl -MIO::Socket::INET -e '$s=IO::Socket::INET->new("127.0.0.1:8080") or die;print $s "GET / HTTP/1.0\r\n\r\n";while(<$s>){print "got $_" if /^HTTP|^hi/}'
grep -E 'alert|FIOASYNC' $T/err.log | head -2; nginx -c $T/n.conf -s quit; sleep 1
X
docker exec -i sockets-mq sh -c 'cat > /tmp/t.sh' <<'X'
printf 'listener 1883 127.0.0.1\nallow_anonymous true\n' > /tmp/m.conf
mosquitto -c /mosquitto/config/mosquitto.conf >/tmp/m.log 2>&1 & P=$!
sleep 1; mosquitto_sub -p 1883 -t a -C 1 & Q=$!; sleep 1; mosquitto_pub -p 1883 -t a -m hello; wait $Q
kill -TERM $P; i=0; while kill -0 $P 2>/dev/null && [ $i -lt 5 ]; do sleep 1; i=$((i+1)); done
[ $i -lt 5 ] && echo "ended" || echo "still there after 5 s"; kill -9 $P 2>/dev/null
X
go() { # container, uid, what a good end looks like
    want=$3; for how in native snowglob; do
        docker exec $1 rm -rf /tmp/kong /tmp/x /tmp/ng
        if [ $how = native ]; then o=$(docker exec $1 sh /tmp/t.sh 2>&1); else o=$(PK_UID=$2 PK_SECS=50 timeout 60 "$P" run /proc/$(docker inspect -f '{{.State.Pid}}' $1)/root 2 -- /bin/sh /tmp/t.sh 2>/dev/null); fi
        [ "$(echo "$o" | grep -c "$want")" = 2 ] && echo "ok     $1, $how" || { echo "WRONG  $1, $how:"; echo "$o" | tail -5; bad=1; }
    done; }
bad=0; go sockets-kong 1000 '^800[01] HTTP/1.1 [24]0'; go sockets-mq 0 '^hello$\|^ended$'; go sockets-ng 0 '^got HTTP/1.1 200 OK\|^got hi'; go sockets-h3 0 '^ok$'
docker rm -f sockets-kong sockets-mq sockets-ng sockets-h3 >/dev/null; exit $bad
