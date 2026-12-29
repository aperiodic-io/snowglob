#!/bin/sh
# Make what template.toml copies: pytest without compiled files, and the launcher.
set -eu
cd "$(dirname "$0")"
rm -rf site
python3 -m pip install -q --no-compile --only-binary :all: --python-version 3.12 --implementation py --abi none --platform any \
    --target site/packages pytest==9.2.0
mkdir -p site/bin
rm -rf site/packages/bin
cat > site/bin/pytest <<'X'
#!/usr/local/bin/python3.12
import sys
from pytest import console_main
if __name__ == "__main__":
    sys.exit(console_main())
X
chmod 755 site/bin/pytest
riscv64-linux-gnu-gcc -Os -static -nostdlib -ffreestanding -fno-stack-protector -Wall -s -o launch launch.c
