#!/usr/bin/env bash
# Install built release artifacts the way a new user does and use them, against a registry of one's own that has TLS, wants
# a login and lies on a private address. The commands are the ones in the README of the archive, taken from there.
#
#   packaging/try.sh [--dist DIR] [archive] [image] [deb]      default: target/dist, all three, one after the other
#
# Needs root and Docker. Pulls python, postgres, registry, httpd and ubuntu once (SNOWGLOB_DOCKER_MIRROR is honoured), publishes nothing.
# shellcheck disable=SC2015,SC2046,SC2119,SC2120,SC2154,SC2317
set -uo pipefail
. "$(dirname "$0")/../scripts/lib.sh"
dist=$SNOWGLOB/target/dist parts=()
while [ $# -gt 0 ]; do
    case $1 in --dist) dist=$(realpath "$2"); shift ;; archive | image | deb) parts+=("$1") ;; *) sed -n '2,8p' "$0" | cut -c3-; exit 2 ;; esac
    shift
done
[ ${#parts[@]} -gt 0 ] || parts=(archive image deb)
docker info > /dev/null 2>&1 || { echo "try: Docker does not run here"; exit 77; }
[ "$(id -u)" = 0 ] || { echo "try: needs root, to become other users"; exit 77; }
arch=$(uname -m) work=$(mktemp -d) id=snowglob-try-$$ rc=0
chmod 755 "$work"
file() { set -- "$dist"/snowglob-*-"$arch"-linux"$1"; [ -e "$1" ] || { echo "try: no artifact $1" >&2; exit 2; }; echo "$1"; }
end() {
    [ -s "$work/home/pid" ] && kill "$(cat "$work/home/pid")" 2> /dev/null
    docker rm -f "$id-registry" "$id-image" "$id-deb" > /dev/null 2>&1
    docker volume rm "$id-data" "$id-net" > /dev/null 2>&1
    docker rmi "$id-python" > /dev/null 2>&1
    rm -rf "$work"
}
trap end EXIT
say() { printf 'try: %-8s %-52s %s\n' "$part" "$1" "$2"; [ "$2" = ok ] || { rc=1; tail -n 12 "$work/out"; }; }
check() { local what=$1; shift; if "$@" > "$work/out" 2>&1; then say "$what" ok; else say "$what" FAILED; grep -m 5 '^E  ' "$work/out"; return 1; fi; }

# ---- the registry -------------------------------------------------------------------------------
image() { # what is pulled goes by its short name afterwards
    docker image inspect "$1" > /dev/null 2>&1 && return
    local from=${SNOWGLOB_DOCKER_MIRROR:-docker.io}/library/$1
    docker pull -q "$from" > /dev/null && docker tag "$from" "$1" || { echo "try: cannot pull $1"; exit 77; }
}
registry() {
    ip=$(docker network inspect bridge -f '{{(index .IPAM.Config 0).Gateway}}') part=registry
    for i in registry:3 httpd:2-alpine python:3.12-alpine postgres:17-alpine; do image $i; done
    mkdir "$work/reg"
    # An authority of one's own and a certificate by it, as companies have them.
    (cd "$work/reg" && openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj "/CN=try authority" -keyout ca.key -out ca.crt &&
        openssl req -newkey rsa:2048 -nodes -subj "/CN=try" -keyout key -out csr &&
        openssl x509 -req -in csr -CA ca.crt -CAkey ca.key -CAcreateserial -days 2 -extfile <(echo "subjectAltName=IP:$ip,IP:127.0.0.1") -out crt) > "$work/out" 2>&1 || { cat "$work/out"; exit 2; }
    docker run --rm httpd:2-alpine htpasswd -Bbn robot s3cret > "$work/reg/users"
    docker run -d --name "$id-registry" -p 0:5000 -v "$work/reg:/reg:ro" -e REGISTRY_HTTP_TLS_CERTIFICATE=/reg/crt -e REGISTRY_HTTP_TLS_KEY=/reg/key \
        -e REGISTRY_AUTH=htpasswd -e REGISTRY_AUTH_HTPASSWD_REALM=try -e REGISTRY_AUTH_HTPASSWD_PATH=/reg/users registry:3 > /dev/null || exit 2
    port=$(docker port "$id-registry" 5000 | head -n 1 | sed 's/.*://') own=$ip:$port
    for _ in $(seq 50); do curl -sk -o /dev/null "https://127.0.0.1:$port/v2/" && break; sleep 0.2; done
    export DOCKER_CONFIG=$work/docker
    # As in Ubuntu's images, resolv.conf is a link to what isn't there. Docker lets no Dockerfile do this.
    linked() {
        local c
        c=$(docker create python:3.12-alpine) && mkdir -p "$work/link/etc" && ln -s ../run/systemd/resolve/stub-resolv.conf "$work/link/etc/resolv.conf" &&
            docker export "$c" | tar --delete etc/resolv.conf > "$work/image.tar" && tar -rf "$work/image.tar" -C "$work/link" etc/resolv.conf &&
            docker import -c "ENV PATH=/usr/local/bin:/usr/local/sbin:/usr/sbin:/usr/bin:/sbin:/bin" "$work/image.tar" "$id-python"
        docker rm "$c"
        rm "$work/image.tar"
    }
    push() {
        echo s3cret | docker login -u robot --password-stdin "127.0.0.1:$port" || return
        linked
        for i in $id-python=python:1 postgres:17-alpine=postgres:17; do
            docker tag "${i%=*}" "127.0.0.1:$port/team/${i#*=}" && docker push -q "127.0.0.1:$port/team/${i#*=}" || return
            docker rmi "127.0.0.1:$port/team/${i#*=}"
        done
    }
    check "login and push" push || exit 2
    unset DOCKER_CONFIG
    # Trust in this authority, next to that in everybody else's.
    cat /etc/ssl/certs/ca-certificates.crt "$work/reg/ca.crt" > "$work/ca.crt"
    chmod 644 "$work/ca.crt"
}

# ---- what every way of installing has to do --------------------------------------------------------
# URL KEY: snowglob runs a program of the image from our registry, copies are independent.
use() {
    PYTHONPATH=$SNOWGLOB/sdk/python/src python3 - "$1" "$2" "$own/team/python:1" <<'PY'
import sys, time
from snowglob import Snowglob
url, key, image = sys.argv[1:]
with Snowglob(url=url, api_key=key) as snowglob:
    end = time.time() + 100
    while (t := snowglob.template("default")).status == "building" and time.time() < end:
        time.sleep(0.2)
    assert t.status == "ready" and t.image == image, t
    with snowglob.machine() as m:
        r = m.exec("uname -m; python3 -c 'print(6*7)'; echo one > /work/f").check()
        assert r.output == "x86_64\n42\n", r.output
        with m.fork(2) as forks:
            forks[0].exec("echo two > /work/f").check()
            assert [x.exec("cat /work/f").output for x in (forks[0], forks[1], m)] == ["two\n", "one\n", "one\n"]
print("ok")
PY
}
loaded() { # url key: a machine of an image that came from a file
    PYTHONPATH=$SNOWGLOB/sdk/python/src python3 - "$1" "$2" <<'PY'
import sys
from snowglob import Snowglob
with Snowglob(url=sys.argv[1], api_key=sys.argv[2]) as snowglob:
    t = snowglob.build_template("loaded", "local:python:3.12-alpine")
    assert t.status == "ready", t
    with snowglob.machine(template="loaded") as m:
        assert m.exec("python -c 'print(6*7)'").check().output == "42\n"
print("ok")
PY
}
# The address of our registry stands for one of a company's: private, so the operator has to permit it. For the servers here, which
# run in containers, it is another host's.
rules() { printf '{"allow":[{"cidr":"%s/32","ports":[%s]}],"permit_private":["%s/32"]}\n' "$ip" "${own#*:}" "$ip"; }
network() { # url key: a machine that asks reaches it, another one doesn't
    PYTHONPATH=$SNOWGLOB/sdk/python/src python3 - "$1" "$2" "$ip" "${own#*:}" <<'PY'
import sys
from snowglob import Snowglob
url, key, ip, port = sys.argv[1:]
reach = f"python3 -c \"import socket; socket.create_connection(('{ip}', {port}), 5); print('reached')\""
with Snowglob(url=url, api_key=key) as snowglob:
    with snowglob.machine(network={"allow": [{"cidr": ip + "/32", "ports": [int(port)]}]}) as m, snowglob.machine() as other:
        r = m.exec(reach)
        assert r.output == "reached\n", r
        assert m.exec(reach.replace(port, "1")).exit_code != 0, "a port outside the rules"
        assert m.exec("test ! -L /etc/resolv.conf && cat /etc/resolv.conf").output == "nameserver 10.0.2.3\n", "a link leads its file away"
        assert other.exec("readlink /etc/resolv.conf").output == "../run/systemd/resolve/stub-resolv.conf\n", "the control: the image has the link"
        assert "unreachable" in other.exec(reach).output, "a machine that did not ask"
print("ok")
PY
}
# The commands under "try: NAME" in the README of the archive, with our registry for the one in the text.
readme=$work/README.md
block() {
    local b
    b=$(awk -v n="<!-- try: $1 -->" '$0 == n { on = 1; next } on && /^```/ { if (++f == 2) exit; next } on && f' "$readme" | sed "s/registry\.example\.com/$own/")
    [ -n "$b" ] || { echo "try: the README has no commands named $1" >&2; exit 2; }
    printf 'set -e\n%s\n' "$b"
}
wait_for() { # seconds, command...: until its output has the words $want
    local n=$1; shift
    for _ in $(seq $((n * 5))); do grep -qF "$want" < <("$@" 2>&1) && return; sleep 0.2; done
    "$@"; echo "waited $n s for: $want"; return 1
}

archive() {
    local home=$work/home t0 dir pid
    install -d -o 1000 -g 1000 "$home"
    install -o 1000 -g 1000 -m 644 "$(file .tar.gz)" "$dist/SHA256SUMS" "$home/"
    # Nothing of ours: no capabilities, no environment, no configuration.
    me() { (cd "$dir" && exec setpriv --reuid 1000 --regid 1000 --clear-groups --bounding-set=-all --no-new-privs env -i PATH="$PATH" HOME="$home" SSL_CERT_FILE="$work/ca.crt" "$@"); }
    t0=$(date +%s)
    [ "$(block start | tail -n 1 | sed 's/ *#.*//')" = "./snowglob serve --console" ] || { echo "try: the first commands should end with the start"; exit 2; }
    block start | sed '$d' > "$work/start"
    dir=$home
    check "unpack" me sh "$work/start" || return
    dir=$(echo "$home"/snowglob-*/)
    # The shell becomes the server, so that we know whom to stop.
    { echo "echo \$\$ > $home/pid"; block registry | sed 's/^\.\/snowglob serve/exec & --console/'; } > "$work/serve"
    echo s3cret | me sh "$work/serve" > "$work/log" 2>&1 &
    want="template default is ready" check "start with a registry of one's own" wait_for 60 cat "$work/log" || return
    pid=$(cat "$home/pid")
    grep -E '^(engine|template)' "$work/log"
    # stdout was a pipe: no key in the log. Make one for the checks below; a manager key, as the first-run key was.
    key=$(me ./snowglob keys manager try | head -n 1)
    block first > "$work/first"
    dir=$home
    check "the first commands" me sh "$work/first"
    grep -q '^hello$' "$work/out" && grep -q x86_64 "$work/out" || say "their output" FAILED
    echo "try: $part  from the archive to the first answers: $(($(date +%s) - t0)) s"
    dir=$(echo "$home"/snowglob-*/)
    block python > "$work/python"
    check "the Python package, offline" me PIP_NO_INDEX=1 SNOWGLOB_API_KEY="$key" sh "$work/python"
    block agent > "$work/agent"
    block tests > "$work/tests"
    # What the examples need besides comes from PyPI, and Postgres from our registry.
    examples() { me SNOWGLOB_API_KEY="$key" POSTGRES_IMAGE="$own/team/postgres:17" HTTPS_PROXY="${HTTPS_PROXY:-}" NO_PROXY=127.0.0.1 PIP_CERT="$work/ca.crt" sh "$1"; }
    check "the agent" examples "$work/agent"
    check "the test suite with Postgres" examples "$work/tests"
    grep -h passed "$work/out"
    check "copies are independent" use http://127.0.0.1:8787 "$key"
    # An image that no registry has, beside the running server. This user has no Docker, so the file is made here.
    docker save python:3.12-alpine > "$home/app.tar"
    block load | sed -n "2s|docker save [^ ]*|cat $home/app.tar|p" > "$work/load"
    check "an image from docker save" me sh "$work/load"
    check "a machine of it" loaded http://127.0.0.1:8787 "$key"
    kill "$pid"
    want="shutting down" check "it stops when asked" wait_for 20 cat "$work/log"
    wait
    rm -f "$home/pid"
}
image_part() {
    # As documented, except for names and the port, and with the certificate of our registry.
    local tag
    block image | sed -n '/^docker run/,/[^\\]$/p' > "$work/run"
    grep -q -- '--read-only --cap-drop ALL' "$work/run" || { echo "try: the README starts the container in another way"; exit 2; }
    tag=$(docker load -i "$(file .image.tar)" 2>&1 | sed -n 's/^Loaded image: //p')
    [ -n "$tag" ] || { say "docker load" FAILED; return; }
    sed -i "s|--name snowglob |--name $id-image -e SSL_CERT_FILE=/ca.crt -v $work/ca.crt:/ca.crt:ro |; s|-v snowglob:|-v $id-data:|; s|127.0.0.1:8787:|127.0.0.1::|; s|snowglob:[0-9.]*\$|$tag serve --listen 0.0.0.0:8787 --data /data --image $own/team/python:1 --network /rules.json|; s|-v $id-data|-v $work/rules.json:/rules.json:ro -v $id-net:/data.network &|" "$work/run"
    rules > "$work/rules.json"
    check "add the registry" sh -c "echo s3cret | docker run --rm -i -v $id-data:/data $tag registry add $own --user robot --data /data" || return
    check "docker run as documented" sh "$work/run" || return
    want="template default is ready" check "start" wait_for 60 docker logs "$id-image" || return
    docker logs "$id-image" 2>&1 | grep -E '^(engine|template)'
    # stdout was a pipe (docker logs): no key in it. Make one for the checks below; a manager key, as the first-run key was.
    key=$(docker exec "$id-image" snowglob keys manager try --data /data | head -n 1)
    check "copies are independent" use "http://$(docker port "$id-image" 8787)" "$key"
    check "the network outside" network "http://$(docker port "$id-image" 8787)" "$key"
    check "an image from docker save" sh -c "docker save python:3.12-alpine | docker exec -i $id-image snowglob image load - --data /data"
    check "a machine of it" loaded "http://$(docker port "$id-image" 8787)" "$key"
    check "a new key in the container" docker exec "$id-image" snowglob keys add me --data /data
}
deb() {
    if ! docker image inspect snowglob-try-systemd > /dev/null 2>&1; then
        image ubuntu:24.04
        docker build -q --network host --build-arg http_proxy="${http_proxy:-}" --build-arg https_proxy="${https_proxy:-}" -t snowglob-try-systemd - > /dev/null <<'D' || { say "an image with systemd" FAILED; return; }
FROM ubuntu:24.04
RUN apt-get update -q && apt-get install -yq --no-install-recommends systemd systemd-sysv dbus sudo ca-certificates
CMD ["/sbin/init"]
D
    fi
    docker run -d --name "$id-deb" --privileged --tmpfs /run --tmpfs /tmp -v "$work/ca.crt:/etc/try.crt:ro" -p 127.0.0.1::8787 snowglob-try-systemd > /dev/null
    in_it() { docker exec -i -w /root "$id-deb" "$@"; }
    docker cp -q "$(file .deb)" "$id-deb:/root/"
    want=running wait_for 20 in_it systemctl is-system-running > /dev/null || true
    block deb | sed '/journalctl/d' > "$work/deb"
    check "install and start" in_it sh -s < "$work/deb" || return
    # No image yet: this machine reaches our registry only.
    check "add the registry" sh -c "echo s3cret | docker exec -i $id-deb sudo -u snowglob snowglob registry add $own --user robot --data /var/lib/snowglob" || return
    in_it sh -c "mkdir -p /etc/systemd/system/snowglob.service.d && cat > /etc/systemd/system/snowglob.service.d/override.conf" <<D
[Service]
Environment=SSL_CERT_FILE=/etc/try.crt
ExecStart=
ExecStart=/usr/bin/snowglob serve --listen 0.0.0.0:8787 --data /var/lib/snowglob --image $own/team/python:1 --network /etc/snowglob-network.json
D
    rules | in_it sh -c 'cat > /etc/snowglob-network.json'
    in_it sh -c 'systemctl daemon-reload && systemctl restart snowglob'
    log() { in_it journalctl -u snowglob -o cat --no-pager; }
    want="template default is ready" check "start under the unit" wait_for 60 log || return
    log | grep -E '^(engine|template)' | tail -n 2
    block service > "$work/service"
    check "a new key" in_it sh -s < "$work/service"
    check "copies are independent" use "http://$(docker port "$id-deb" 8787)" "$(docker exec "$id-deb" sudo -u snowglob snowglob keys add try --data /var/lib/snowglob | head -n 1)"
    check "an image from docker save" sh -c "docker save python:3.12-alpine | docker exec -i $id-deb sudo -u snowglob snowglob image load - --data /var/lib/snowglob"
    check "a machine of it" loaded "http://$(docker port "$id-deb" 8787)" "$(docker exec "$id-deb" sudo -u snowglob snowglob keys manager try4 --data /var/lib/snowglob | head -n 1)"
    check "the network outside" network "http://$(docker port "$id-deb" 8787)" "$(docker exec "$id-deb" sudo -u snowglob snowglob keys add try3 --data /var/lib/snowglob | head -n 1)"
    # As an update does: the files are others, the server is still the old one.
    check "installed again under a running server" in_it sh -c 'dpkg -i /root/snowglob-*.deb'
    check "and it still makes machines" use "http://$(docker port "$id-deb" 8787)" "$(docker exec "$id-deb" sudo -u snowglob snowglob keys add try2 --data /var/lib/snowglob | head -n 1)"
    check "restart" in_it systemctl restart snowglob
    check "nothing failed" sh -c "! docker exec $id-deb systemctl --failed --no-legend | grep ."
    check "remove, data stays" in_it sh -c 'apt-get remove -yq snowglob && test -d /var/lib/snowglob && ! test -e /usr/bin/snowglob'
    # The same machine without our package: the commands for the archive, on the data that is there.
    docker exec -i "$id-deb" tar xz -C /root < "$(file .tar.gz)"
    in_it sh -c 'journalctl --rotate -q; journalctl --vacuum-time=1s -q; systemctl reset-failed; ! getent passwd snowglob || userdel snowglob'
    block unit > "$work/unit"
    check "the service from the archive" sh -c "docker exec -i -w /root $id-deb sh -c 'cd snowglob-*/ && sh -s' < $work/unit" || return
    want="template default is ready" check "start with what the package left" wait_for 60 log
}

tar -xzOf "$(file .tar.gz)" --wildcards '*/README.md' > "$readme"
registry
for part in "${parts[@]}"; do case $part in image) image_part ;; *) "$part" ;; esac; done
[ $rc = 0 ] && echo "try: ok" || echo "try: FAILED"
exit $rc
