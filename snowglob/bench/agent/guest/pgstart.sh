#!/bin/sh
su postgres -c "pg_ctl -D $PGDATA -w -t 120 -l /tmp/pg.log start" >/dev/null
