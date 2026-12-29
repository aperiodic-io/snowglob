#!/bin/sh
# $1: output path (default stub.elf). $2: extra compiler flags, e.g. "-DSNOWGLOB_PROBE" for the test-only probe build.
cd "$(dirname "$0")" && gcc -O2 -w -ffreestanding -fno-stack-protector -fcf-protection=none -fno-asynchronous-unwind-tables -mgeneral-regs-only -mfsgsbase -fpie -nostdlib -static -Wl,-Ttext-segment=0x700000000000 -Wl,--build-id=none -Wl,-z,noexecstack $2 stub.c -o "${1:-stub.elf}"
