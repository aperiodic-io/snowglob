#!/usr/bin/env bash
# Check the expected Linux ABI for this build. Run once per target.
set -eu
ulimit -c 0
cd "$(dirname "$0")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
case "$(uname -sm)" in
    "Linux x86_64") expected='62 9 144 12 4 040000 0200000 0400000 020200000' ;;
    "Linux aarch64") expected='183 222 128 16 8 0200000 040000 0100000 020040000' ;;
    *) echo "NOT RUN: tests/port/abi.sh: needs Linux amd64 or arm64"; exit 77 ;;
esac
cc -std=c11 -O2 -Wall -Wextra -Werror abi.c -o "$work/abi"
actual=$("$work/abi")
echo "ELF mmap stat epoll data O_DIRECT O_DIRECTORY O_NOFOLLOW O_TMPFILE"
echo "$actual"
if [ "$actual" != "$expected" ]; then
    echo "expected $expected" >&2
    exit 1
fi
cc -std=c11 -O2 -Wall -Wextra -Werror -pthread context.c -lm -o "$work/context"
timeout 10 "$work/context"
