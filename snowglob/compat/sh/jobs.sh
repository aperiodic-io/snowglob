# background jobs: wait, $!, exit codes, kill, parallel sleeps, orphans
(exit 4) & wait $!; echo $?
sleep 100 & p=$!; kill $p; wait $p; echo "killed: $?"
sleep 100 & p=$!; kill -9 $p; wait $p 2>/dev/null; echo "killed: $?"
for i in 1 2 3 4 5; do (sleep 0.0$i; exit $i) & eval "p$i=$!"; done
for i in 1 2 3 4 5; do eval "wait \$p$i"; echo "job $i: $?"; done
wait; echo "nothing left: $?"
wait 99999999; echo "unknown: $?"
t0=$(date +%s); for i in 1 2 3 4 5 6 7 8 9 10; do sleep 1 & done; wait; t1=$(date +%s); [ $((t1 - t0)) -lt 8 ] && echo "ran in parallel"
{ echo background; } & wait
(sleep 0.05; echo late > late) & while [ ! -s late ]; do sleep 0.01; done; cat late
sleep 50 & kill -0 $! && echo alive; kill $!; wait $!; kill -0 $! 2>/dev/null || echo gone
timeout 0.1 sleep 10; echo "timeout: $?"
timeout 5 sh -c 'exit 6'; echo "timeout: $?"
