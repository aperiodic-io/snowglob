#!/bin/sh
# $1: output path (default stub.elf). $2: extra compiler flags, e.g. "-DSNOWGLOB_PROBE" for the test-only probe build.
# CC and CFLAGS add the compiler and flags, split as shell words; scripts/sanitizers.py uses CFLAGS for UBSan.
cd "$(dirname "$0")" || exit 1
# shellcheck disable=SC2086
${CC:-gcc} -O2 -w -ffreestanding -fno-stack-protector -fcf-protection=none -fno-asynchronous-unwind-tables -mgeneral-regs-only -mfsgsbase -fpie -nostdlib -static -Wl,-Ttext-segment=0x700000000000 -Wl,--build-id=none -Wl,-z,noexecstack ${CFLAGS:-} $2 stub.c -o "${1:-stub.elf}"
