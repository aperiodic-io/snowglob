#!/usr/bin/env bash
# Fetch, verify and build every competitor and guest into .cache/ (about 3 GB). Re-runnable: finished steps are skipped.
#   ./setup.sh            all steps
#   ./setup.sh STEP...    named steps (apt fetch rootfs guests wasm libriscv risky blink criu pglite pg tcg aot)
# A failed step does not stop the others: the harness reports the competitor as unavailable, with the reason.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
source "$here/pins.env"
C="$here/.cache"; mkdir -p "$C"/{dl,src,bin,rootfs,pg,guest,wasm,vm,log}

need() { [ -e "$C/$1" ] && { echo "  have $1"; return 1; }; return 0; }

get() { # url file sha256
  if [ ! -e "$C/dl/$2" ]; then curl -sfL --retry 3 -o "$C/dl/$2.part" "$1" && mv "$C/dl/$2.part" "$C/dl/$2" || { echo "download failed: $1" >&2; return 1; }; fi
  local got; got=$(sha256sum "$C/dl/$2" | cut -d' ' -f1)
  [ "$got" = "$3" ] || { echo "hash mismatch for $2: $got" >&2; return 1; }
}

devices() { # the minimum a chroot needs
  local n; mkdir -p "$1/dev/shm"
  for n in "null 1 3" "zero 1 5" "full 1 7" "random 1 8" "urandom 1 9"; do set -- "$1" $n; [ -e "$1/dev/$2" ] || mknod -m 666 "$1/dev/$2" c "$3" "$4"; done
}

clone() { # repo dir rev
  [ -d "$C/src/$2/.git" ] || git init -q "$C/src/$2"
  [ "$(git -C "$C/src/$2" rev-parse HEAD 2>/dev/null)" = "$3" ] && return 0
  git -C "$C/src/$2" fetch -q --depth 1 "https://github.com/$1" "$3" && git -C "$C/src/$2" checkout -q FETCH_HEAD
}

step_apt() {
  DEBIAN_FRONTEND=noninteractive apt-get install -y -qq qemu-user-static qemu-system-misc qemu-system-x86 bubblewrap crun runc squashfs-tools \
    cpio zstd pkg-config unzip libprotobuf-dev libprotobuf-c-dev protobuf-c-compiler protobuf-compiler python3-protobuf \
    libcap-dev libnl-3-dev libnet1-dev libbsd-dev uuid-dev libaio-dev cmake build-essential
}

step_fetch() {
  local A=https://dl-cdn.alpinelinux.org/alpine/$ALPINE/main
  while read -r sum file url; do [ -n "$sum" ] && { get "$url" "$file" "$sum" || return 1; }; done <<EOF
$(sed -e "s|@ALPINE@|$A|" -e "s|@WASMTIME@|$WASMTIME|g" -e "s|@GVISOR@|$GVISOR|" -e "s|@PYWASI@|$PYWASI|" "$here/downloads.txt" | grep -v '^#')
EOF
  need wasm/wasmtime && tar -xf "$C/dl/wasmtime.tar.xz" -C "$C/wasm" --strip-components=1
  need wasm/python/python.wasm && mkdir -p "$C/wasm/python" && unzip -qo "$C/dl/pywasi.zip" -d "$C/wasm/python"
  need zig/ziglang && mkdir -p "$C/zig" && unzip -qo "$C/dl/ziglang.whl" -d "$C/zig"
  need src/sqlite && mkdir -p "$C/src/sqlite" && unzip -qoj "$C/dl/sqlite-amal.zip" -d "$C/src/sqlite" \
    && unzip -qoj "$C/dl/sqlite-src.zip" '*/test/speedtest1.c' -d "$C/src/sqlite"
  need bin/gvisor && mkdir -p "$C/bin/gvisor" && tar -xjf "$C/dl/gvisor.tar.bz2" -C "$C/bin/gvisor"
  return 0
}

step_rootfs() { # python:3.14-alpine + sqlite CLI + GNU gzip, same versions on both ISAs
  local pair a d
  for pair in x86_64:amd64 riscv64:riscv64; do a=${pair%:*}; d=${pair#*:}
    if need rootfs/$a; then
      python3 -I "$here/fetch_image.py" library/python "$PYTHON_IMAGE" $d "$C/rootfs/$a.part" || return 1
      for p in sqlite gzip; do tar -xzf "$C/dl/$a-$p.apk" -C "$C/rootfs/$a.part" --exclude='.*' 2>/dev/null; done
      mkdir -p "$C/rootfs/$a.part"/{proc,dev,sys,tmp,work,bench,run}; devices "$C/rootfs/$a.part"
      mv "$C/rootfs/$a.part.image.json" "$C/rootfs/$a.image.json"; mv "$C/rootfs/$a.part" "$C/rootfs/$a"
    fi
  done
  # The Docker image ships no .pyc files, so every start on a read-only root would recompile the standard library. Compile
  # once, for everybody. Bytecode does not depend on the ISA.
  local X="$C/rootfs/x86_64" L=usr/local/lib/python3.14
  chroot "$X" /usr/local/bin/python3 -m compileall -q --invalidation-mode unchecked-hash /$L
  (cd "$X" && find $L -name '*.pyc' -print0 | tar --null -cf - -T -) | tar -xf - -C "$C/rootfs/riscv64"
}

step_guests() { # one compiler (zig cc = clang + musl) for all three ISAs, so code generation differences are the ISA's
  local zig="$C/zig/ziglang/zig" t out x extra pids=() S="$C/src/sqlite" SQL="-DSQLITE_THREADSAFE=0 -DSQLITE_OMIT_LOAD_EXTENSION"
  gcc -O2 -Wall -o "$C/bin/runner" "$here/runner.c" -lm || return 1
  gcc -O1 -ffp-contract=off -o "$C/guest/kern-ref" "$here/guest/kern.c" -lm || return 1 # reference answers: another compiler
  for t in x86_64-linux-musl riscv64-linux-musl wasm32-wasi; do
    out="$C/guest/${t%%-*}"; mkdir -p "$out"; x="-static"; extra=""
    [ $t = wasm32-wasi ] && { x="-DSQLITE_OMIT_WAL -D_WASI_EMULATED_SIGNAL -D_WASI_EMULATED_PROCESS_CLOCKS -D_WASI_EMULATED_GETPID -lwasi-emulated-signal -lwasi-emulated-process-clocks -lwasi-emulated-getpid"; extra="$here/guest/wasi_stubs.c"; }
    "$zig" cc -target $t -O2 -ffp-contract=off -s $x -o "$out/kern" "$here/guest/kern.c" || return 1
    [ $t = wasm32-wasi ] || "$zig" cc -target $t -O2 -s $x -o "$out/init" "$here/guest/init.c" || return 1
    [ -e "$out/speedtest1" ] || { "$zig" cc -target $t -O2 -s -w $x $SQL -I"$S" -o "$out/speedtest1" "$S/speedtest1.c" "$S/sqlite3.c" & pids+=($!); }
    [ -e "$out/sqlite3" ] || { "$zig" cc -target $t -O2 -s -w $x $SQL -I"$S" -o "$out/sqlite3" "$S/shell.c" "$S/sqlite3.c" $extra & pids+=($!); }
  done
  for p in "${pids[@]}"; do wait "$p" || return 1; done
  mkdir -p "$C/guest/bench/pyperformance"
  for t in nbody richards spectral_norm json_dumps hexiom; do unzip -qop "$C/dl/pyperformance.whl" "benchmarks/bm_$t/run_benchmark.py" > "$C/guest/bench/pyperformance/bm_$t.py"; done
  cp -r "$here"/guest/*.py "$here"/guest/*.sh "$here"/guest/pyshim "$C/guest/bench/"
  # 4 MiB of word-like text, the same bytes everywhere
  python3 -c 'import random; r = random.Random(1); w = ["".join(r.choices("etaoinshrdlucmfw", k=r.randint(2, 9))) for _ in range(5000)]
o = bytearray()
while len(o) < 4 << 20: o += (" ".join(r.choices(w, k=12)) + "\n").encode()
open("'"$C/guest/bench/corpus.txt"'", "wb").write(o[:4 << 20])'
  for t in x86_64 riscv64; do cp -r "$C/guest/bench/." "$C/guest/$t"/{kern,speedtest1,sqlite3} "$C/rootfs/$t/bench/"; done
}

step_wasm() { # ahead-of-time compile, the way wasmtime is deployed
  local w="$C/wasm/wasmtime" m
  for m in kern speedtest1 sqlite3; do "$w" compile -o "$C/guest/wasm32/$m.cwasm" "$C/guest/wasm32/$m" || return 1; done
  [ -e "$C/wasm/python/python.cwasm" ] || "$w" compile -o "$C/wasm/python/python.cwasm" "$C/wasm/python/python.wasm"
}

step_libriscv() {
  clone libriscv/libriscv libriscv $LIBRISCV_REV || return 1
  local s="$C/src/libriscv" v
  local common="-DCMAKE_BUILD_TYPE=Release -DRISCV_LIBTCC=OFF -DRISCV_FCSR=ON"
  cmake -S "$s/emulator" -B "$s/b-interp" $common -DRISCV_BINARY_TRANSLATION=OFF >/dev/null
  cmake -S "$s/emulator" -B "$s/b-asmjit" $common -DRISCV_BINARY_TRANSLATION=OFF -DRISCV_ASMJIT=ON >/dev/null
  cmake -S "$s/emulator" -B "$s/b-aot" $common -DRISCV_BINARY_TRANSLATION=ON >/dev/null # compiles guests with the host gcc, caches in /tmp/rvbintr-*
  for v in interp asmjit aot; do cmake --build "$s/b-$v" -j"$(nproc)" >"$C/log/libriscv-$v.log" 2>&1 || return 1; cp "$s/b-$v/rvlinux" "$C/bin/rvlinux-$v"; done
  cmake -S "$here/embed/libriscv" -B "$C/src/b-embed-libriscv" -DLIBRISCV_DIR="$s" -DCMAKE_BUILD_TYPE=Release >/dev/null
  cmake --build "$C/src/b-embed-libriscv" -j"$(nproc)" >"$C/log/libriscv-embed.log" 2>&1 && cp "$C/src/b-embed-libriscv/branch-libriscv" "$C/bin/"
}

step_aot() { # libriscv translates each guest with the host gcc and caches the result in /tmp/rvbintr-*; about 8 minutes per sqlite program
  # The cache key includes the arena size, so these flags must match the ones in adapters.py.
  local t r="$C/bin/rvlinux-aot -s -m 1024 -f 0 --" g="$C/guest/riscv64"
  t=$SECONDS; $r "$g/kern" echo hi >/dev/null </dev/null && echo "$((SECONDS - t)) s" >"$C/log/aot-kern"
  t=$SECONDS; $r "$g/sqlite3" -batch :memory: 'select 1' >/dev/null </dev/null && echo "$((SECONDS - t)) s" >"$C/log/aot-sqlite3"
  t=$SECONDS; $r "$g/speedtest1" --size 1 --memdb >/dev/null </dev/null && echo "$((SECONDS - t)) s" >"$C/log/aot-speedtest1"
}

step_risky() {
  clone AminRezaei0x443/risky risky $RISKY_REV || return 1
  (cd "$C/src/risky" && cargo build --release -q --locked -p risky-cli --features jit) && cp "$C/src/risky/target/release/risky" "$C/bin/" || return 1
  CARGO_TARGET_DIR="$C/src/risky/target" cargo build --release -q --manifest-path "$here/embed/risky/Cargo.toml" && cp "$C/src/risky/target/release/branch-risky" "$C/bin/"
}

step_blink() {
  clone jart/blink blink $BLINK_REV || return 1
  (cd "$C/src/blink" && ./configure --static >/dev/null && make -j"$(nproc)" o//blink/blink) >"$C/log/blink.log" 2>&1 || return 1
  # Static, and run inside a real chroot: Blink's own -C overlay follows absolute symlinks (/bin/sed -> /bin/busybox) on the HOST.
  cp "$C/src/blink/o/blink/blink" "$C/bin/"; cp "$C/bin/blink" "$C/rootfs/x86_64/bench/"
}

step_criu() {
  clone checkpoint-restore/criu criu $CRIU_REV || return 1
  make -C "$C/src/criu" -j"$(nproc)" criu >"$C/log/criu.log" 2>&1 && cp "$C/src/criu/criu/criu" "$C/bin/"
}

step_pglite() { (mkdir -p "$C/pglite" && cd "$C/pglite" && npm install --silent --no-audit --no-fund --ignore-scripts @electric-sql/pglite@$PGLITE) && cp "$here/guest/pglite.mjs" "$C/pglite/"; }

step_pg() { # postgres:19-alpine, initdb'd once per ISA (riscv64 under qemu-user)
  python3 "$here/binfmt.py" || return 1
  local pair a d
  for pair in x86_64:amd64 riscv64:riscv64; do a=${pair%:*}; d=${pair#*:}; r="$C/pg/$a"
    if need pg/$a; then
      python3 -I "$here/fetch_image.py" library/postgres "$POSTGRES_IMAGE" $d "$r.part" || return 1
      mkdir -p "$r.part"/{pgdata,proc,dev,sys,tmp,run,bench}; devices "$r.part"; cp "$here/guest/pg.sql" "$r.part/bench/"; [ $a = x86_64 ] && cp "$C/bin/blink" "$r.part/bench/"
      chown 70:70 "$r.part/pgdata"; chmod 700 "$r.part/pgdata"; chmod 1777 "$r.part/tmp"
      "$C/bin/runner" --timeout 300 --chroot "$r.part" --uid 70 -- /usr/local/bin/initdb -D /pgdata -A trust --no-sync --locale=C -E UTF8 | grep -q Success || return 1
      mv "$r.part.image.json" "$r.image.json"; mv "$r.part" "$r"
    fi
  done
}

step_tcg() { # kernel + modules from Alpine's linux-lts package, the same version for both ISAs
  local a
  for a in x86_64 riscv64; do mkdir -p "$C/vm/$a/k"; need vm/$a/k/boot && tar -xzf "$C/dl/$a-linux-lts.apk" -C "$C/vm/$a/k" --wildcards 'lib/modules/*' 'boot/*' 2>/dev/null; done
  python3 "$here/vm_build.py" "$C"
}

[ $# -eq 0 ] && set -- apt fetch rootfs guests wasm libriscv risky blink criu pglite pg tcg aot
bad=()
for s in "$@"; do echo "== $s"; "step_$s" || { echo "!! step $s failed"; bad+=("$s"); }; done
[ ${#bad[@]} -eq 0 ] || { echo "failed: ${bad[*]}"; exit 1; }
