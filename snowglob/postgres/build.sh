#!/bin/bash
# build.sh <work dir> [base|snowglob]     cross-compile PostgreSQL 17.12 for riscv64 musl (Alpine 3.25) on any Linux host
#
# base = unpatched, snowglob = with patches/*.patch. Both use the same compiler and flags, so they can be compared.
# Result: <work>/<variant>/install/usr/local/{bin,lib,share}. `postgres` alone is a drop-in for the file in
# postgres:17-alpine: same version, same catalog, same configure options (minus LLVM, Perl, Python and Tcl).
# Needs: clang and lld (>= 16), make, bison, flex, perl, curl, and an x86-64 or aarch64 `apk` (APK=...).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
work=$(mkdir -p "$1" && cd "$1" && pwd) variant=${2:-snowglob}
ver=17.12 sha=9cf136a703d8ee2f83465c43be4e9e8e7930c82b0bfba13be7e2537be769ac55
alpine=${ALPINE_MIRROR:-https://dl-cdn.alpinelinux.org}/v3.25
sys=$work/sysroot src=$work/$variant/src

if [ ! -e "$sys/usr/lib/libssl.so" ]; then
  mkdir -p "$sys/etc/apk"
  printf '%s\n' "$alpine/main" "$alpine/community" > "$sys/etc/apk/repositories"
  ${APK:-apk} --root "$sys" --arch riscv64 --initdb --no-scripts --no-cache ${APK_KEYS:+--keys-dir "$APK_KEYS"} add \
    musl-dev gcc linux-headers openssl-dev icu-dev libxml2-dev zstd-dev lz4-dev krb5-dev openldap-dev zlib-dev readline-dev util-linux-dev libxslt-dev
fi
if [ ! -d "$src" ]; then
  [ -e "$work/pg.tar.bz2" ] || curl -sSfL -o "$work/pg.tar.bz2" https://ftp.postgresql.org/pub/source/v$ver/postgresql-$ver.tar.bz2
  echo "$sha  $work/pg.tar.bz2" | sha256sum -c --quiet
  mkdir -p "$src"; tar xf "$work/pg.tar.bz2" -C "$src" --strip-components=1
  # As the official image does: its psql and entrypoint look for the socket there.
  sed -i -E 's!^(#define DEFAULT_PGSOCKET_DIR +)"/tmp"!\1"/run/postgresql"!' "$src/src/include/pg_config_manual.h"
  grep -q 'PGSOCKET_DIR.*"/run/postgresql"' "$src/src/include/pg_config_manual.h"
  if [ "$variant" != base ]; then
    for p in "$here"/patches/*.patch; do patch -d "$src" -p1 --no-backup-if-mismatch < "$p"; done
  fi
fi
cd "$src"
if [ ! -e config.status ]; then
  export PKG_CONFIG_SYSROOT_DIR=$sys PKG_CONFIG_LIBDIR=$sys/usr/lib/pkgconfig:$sys/usr/share/pkgconfig
  gcc=$(ls -d "$sys"/usr/lib/gcc/riscv64-alpine-linux-musl/*)
  tool="--target=riscv64-alpine-linux-musl --sysroot=$sys --gcc-install-dir=$gcc"
  # Tests that configure can only answer by running a program. Without the second one extensions cannot load.
  answers=(ac_cv_file__dev_urandom=yes pgac_cv_prog_cc_LDFLAGS_EX_BE__Wl___export_dynamic=yes pgac_cv__128bit_int=yes pgac_cv__128bit_int_bug=ok)
  ./configure --host=riscv64-alpine-linux-musl --build="$(uname -m)-linux-gnu" --prefix=/usr/local \
    CC="clang $tool -march=rv64gc -mabi=lp64d" CXX="clang++ $tool" CFLAGS="${CFLAGS:--O2}" LDFLAGS="-fuse-ld=lld -Wl,--as-needed" \
    AR=llvm-ar RANLIB=llvm-ranlib STRIP=llvm-strip "${answers[@]}" \
    --with-system-tzdata=/usr/share/zoneinfo --with-pgport=5432 --disable-rpath \
    --enable-tap-tests=no --with-gssapi --with-ldap --with-openssl --with-libxml --with-uuid=e2fs --with-libxslt --with-icu --with-lz4 --with-zstd \
    > configure.log 2>&1 || { tail -20 configure.log; exit 1; }
fi
make -s -j"$(nproc)" -C src/backend generated-headers > make.log 2>&1
make -s -j"$(nproc)" >> make.log 2>&1 || { grep -m20 -E 'error|Error' make.log; exit 1; }
make -s -j"$(nproc)" -C contrib >> make.log 2>&1
rm -rf "$work/$variant/install"
make -s install DESTDIR="$work/$variant/install" >> make.log 2>&1
make -s -C contrib install DESTDIR="$work/$variant/install" >> make.log 2>&1
file "$work/$variant/install/usr/local/bin/postgres"
