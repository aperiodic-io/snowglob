# Test programs. `make` builds the riscv64 ones, `make native` the x86-64 ones used only to check
# expectations against this machine's own Linux. Use ./bundle first: it fetches the musl sysroot.
NAMES := $(patsubst c/%.c,%,$(wildcard c/*/*.c))
CC64  ?= riscv64-linux-gnu-gcc
STRIP ?= riscv64-linux-gnu-strip
CF    := -O1 -static -w -U_FORTIFY_SOURCE -pthread -Ic
ROOT  := build/roots/c
MUSL  := build/sysroot-musl/usr
GCCD  := $(shell $(CC64) -print-file-name=include)
KHDR  ?= /usr/riscv64-linux-gnu/include

all: glibc musl
glibc: $(NAMES:%=$(ROOT)/glibc/%)
musl:  $(NAMES:%=$(ROOT)/musl/%)
native: $(NAMES:%=build/roots/c-native/glibc/%)

$(ROOT)/glibc/%: c/%.c c/t.h
	@mkdir -p $(@D)
	$(CC64) $(CF) -s -o $@ $< -lm

# gcc plus Alpine's musl: only the C library, its headers and start files differ.
build/khdr:
	@mkdir -p $@
	@ln -sfn $(KHDR)/linux $(KHDR)/asm $(KHDR)/asm-generic $@/

$(ROOT)/musl/%: c/%.c c/t.h | build/khdr
	@mkdir -p $(@D)
	$(CC64) $(CF) -s -nostdinc -isystem $(MUSL)/include -isystem $(GCCD) -isystem build/khdr \
	  -nostdlib -o $@ $(MUSL)/lib/crt1.o $(MUSL)/lib/crti.o $< -L$(MUSL)/lib \
	  -Wl,--start-group -lc -lgcc -Wl,--end-group $(MUSL)/lib/crtn.o

build/roots/c-native/glibc/%: c/%.c c/t.h
	@mkdir -p $(@D)
	cc $(CF) -s -o $@ $< -lm

.PHONY: all glibc musl native
