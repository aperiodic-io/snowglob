#!/bin/sh
# go: compile a part of the standard library anew, then run tests of three packages
export GOCACHE=/tmp/gc$$ GOFLAGS=-mod=mod GOTOOLCHAIN=local HOME=/tmp PATH=/usr/local/go/bin:$PATH
t() { awk "{printf \"%d\", \$1*1000}" /proc/uptime; }
a=$(t); go build -o /tmp/gofmt$$ cmd/gofmt || exit 1; b=$(t); go test strings sort bufio >/tmp/o$$ 2>&1 || { cat /tmp/o$$; exit 1; }; c=$(t)
echo "build $(( (b-a) )) ms, test $(( (c-b) )) ms"; rm -rf $GOCACHE
