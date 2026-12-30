#!/bin/sh
# roots.sh PART: the three test containers (xcc xpy xpg) for the public CI, from Alpine's own
# package server alone, no registry and nothing private. The private repository's arch/faults/roots.sh
# does the same on its own machines; this copy is the public one, self-contained, for ubuntu-latest.
#
#   roots.sh xcc | xpy | xpg
#
# Needs Docker and root. Each container runs with --network none; the packages are fetched at build
# time through the host's network. Alpine 3.25.1, pinned by its sha256.
set -e
V=3.25.1
SUM=b1382140c8e6c1b83d2aa7a1e2f1ea96d049110e9e75f79ea64af63ec0fa5a53
T=$(mktemp -d)/minirootfs.tar.gz
trap 'rm -rf "$(dirname "$T")"' EXIT

curl -sfL -o "$T" "https://dl-cdn.alpinelinux.org/alpine/v${V%.*}/releases/x86_64/alpine-minirootfs-$V-x86_64.tar.gz"
echo "$SUM  $T" | sha256sum -c --quiet
docker image inspect alp:1 >/dev/null 2>&1 || docker import "$T" alp:1 >/dev/null

CA=${SSL_CERT_FILE:-/etc/ssl/certs/ca-certificates.crt}
# shellcheck disable=SC2086
r() { docker run --network host $CA_MOUNT $CA_ENV $PROXY "$@"; }
CA_MOUNT=; CA_ENV=; PROXY=
[ -z "$CA" ] || { CA_MOUNT="-v $CA:/tmp/ca.crt:ro"; CA_ENV="-e SSL_CERT_FILE=/tmp/ca.crt"; }
[ -z "${HTTPS_PROXY:-}" ] || PROXY="-e https_proxy=$HTTPS_PROXY"

box() {
  docker rm -f "$1" "$1-setup" >/dev/null 2>&1 || true
  n=$1; shift
  r --name "$n-setup" alp:1 /sbin/apk add --no-cache "$@" >/dev/null
  docker commit "$n-setup" "$n:1" >/dev/null
  docker rm -f "$n-setup" >/dev/null
  docker run -d --name "$n" --network none --entrypoint sleep "$n:1" infinity >/dev/null
}

case $1 in
  xcc) box xcc build-base git ;;
  xpy) box xpy python3 py3-pytest py3-pytest-xdist ;;
  xpg) box xpg postgresql17 postgresql17-contrib bash ;;
  *) sed -n '2,10p' "$0" | cut -c3-; exit 2 ;;
esac
