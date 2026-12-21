#!/bin/sh
set -eu
cd "$(dirname "$0")"
OBJCOPY=${OBJCOPY:-/usr/lib/llvm-23/bin/llvm-objcopy}
FLAGS="--target=riscv32 -march=rv32imac_zicsr -mabi=ilp32 -ffreestanding -nostdlib -fno-pic -mno-relax -G0 -Os"
for d in diag1 diag2; do
  clang $FLAGS -c $d.S -o $d.o
  ld.lld-23 -T diag.ld $d.o -o $d.elf
  $OBJCOPY -O binary $d.elf $d.bin
  ls -l $d.bin
done
