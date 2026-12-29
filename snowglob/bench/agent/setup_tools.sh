#!/bin/sh
# Root for the set `tools`: .cache/tools-x86_64, the root of `real` plus GNU grep, ripgrep, Node, and Go. After setup_real.sh. x86-64 only.
set -e
cd "$(dirname "$0")"; X=.cache/tools-x86_64 P=.cache/tools-x86_64.part
[ -d $X ] && exit 0
rm -rf .cache/tools-x86_64.part; cp -a .cache/real-x86_64 $P
cp "${SSL_CERT_FILE:-/etc/ssl/certs/ca-certificates.crt}" $P/tmp/ca.crt; cp /etc/resolv.conf $P/etc/
in_root() { chroot $P /usr/bin/env -i PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin HOME=/root SSL_CERT_FILE=/tmp/ca.crt NODE_EXTRA_CA_CERTS=/tmp/ca.crt \
  https_proxy="$HTTPS_PROXY" "$@"; }
in_root /sbin/apk add --no-cache grep ripgrep nodejs npm go > .cache/apk-tools-x86_64.log
cp -r guest/tools/web $P/web; cp -r guest/tools/go $P/go
in_root sh -c 'cd /web && npm install --no-audit --no-fund --cache /srv/npm > /dev/null && rm -rf node_modules && npm ci --offline --cache /srv/npm --no-audit --no-fund && rm -rf node_modules /srv/npm/_logs'
in_root sh -c 'mkdir -p /tmp; cd /go && export GOROOT=/usr/lib/go GOTELEMETRY=off; go vet ./... ; go version; grep --version | head -1; rg --version | head -1; node --version' | tee .cache/tools-versions.txt
in_root rm -rf /root/.cache/go-build
for d in web go; do in_root sh -c "cd /$d && printf 'node_modules\ndist\n' > .gitignore && git init -q . && git add -A && git commit -qm start"; done
mv $P $X
