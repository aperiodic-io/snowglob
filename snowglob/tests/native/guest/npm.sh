#!/bin/sh
# npm.sh: npm ci with the scripts of its packages, offline from /cache, then tools that start many processes. Name, status, time. Used by ../npm.sh.
cd /tmp; rm -rf q; cp -r /p q; cd q; export HOME=/tmp npm_config_update_notifier=false
u() { cut -d" " -f1 /proc/uptime | tr -d .; }
t() { n=$1; shift; a=$(u); "$@" > /tmp/o 2>&1; c=$?; b=$(u); echo "$n $c $(((b-a)*10)) ms $([ $c = 0 ] || tail -c 300 /tmp/o | tr "\n" " ")"; }
t ci npm ci --offline --cache /cache --no-audit --no-fund
mkdir -p src test; for i in $(seq 24); do echo "export function f$i(a: number): number { let s = 0; for (let i = 0; i < 2e6; i++) s = (s + a * i) % 1000003; return s }" > src/f$i.ts; echo "test('t$i',()=>{let s=0;for(let i=0;i<3e6;i++)s=(s+i*$i)%1000003;expect(s).toBeGreaterThan(-1);expect(require('child_process').execSync('echo $i').toString()).toBe('$i\n')})" > test/t$i.test.js; done
t tsc npx tsc --strict --outDir out --module commonjs src/*.ts
t jest npx jest -w 4 test
t webpack npx webpack --mode production --entry ./out/f1.js
t many sh -c 'for i in $(seq 40); do node -e "require(\"child_process\").execSync(\"sleep 0.2\")" & done; wait'
