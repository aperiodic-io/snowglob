# Runs in the guest as user postgres; see regress-layer.sh. The last lines are the exit status and the differences.
cd /regress && mkdir -p /tmp/regress
if [ -n "$SPARES" ]; then
  for s in "spare_backends=$SPARES" "spare_backend_database='regression'" "spare_backend_tables=1000" "quiet_when_idle=on" "log_min_messages=debug1"; do
    psql -qc "alter system set $s"
  done
  psql -qtc "select pg_reload_conf()"
  # The database does not exist before the tests create it; a reload makes the postmaster try again.
  (sleep 5; psql -qtc "select pg_reload_conf()") &
fi
./pg_regress --inputdir=/regress --expecteddir=/regress --outputdir=/tmp/regress --bindir=/usr/local/bin --dlpath=/regress \
  --no-locale --encoding=UTF8 --max-concurrent-tests=20 --schedule=/regress/parallel_schedule 2>&1
echo "exit $?"
[ ! -e /tmp/regress/regression.diffs ] || cat /tmp/regress/regression.diffs
