#!/bin/sh
set -eu
cd "$(dirname "$0")"
CLANG=${CLANG:-clang}
OBJCOPY=${OBJCOPY:-/usr/lib/llvm-23/bin/llvm-objcopy}
FLAGS="--target=riscv32 -march=rv32imac_zicsr -mabi=ilp32 -ffreestanding -nostdlib -fno-pic -mno-relax -G0 -Os -Wall -Wextra"
$CLANG $FLAGS -c entry.S -o entry.o
$CLANG $FLAGS -c stub.c -o stub.o
ld.lld-23 -T stub.ld entry.o stub.o -o stub.elf
$OBJCOPY -O binary stub.elf stub.bin
ls -l stub.bin
