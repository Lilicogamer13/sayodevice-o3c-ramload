#!/bin/sh
set -eu
cd "$(dirname "$0")"
OBJCOPY=${OBJCOPY:-/usr/lib/llvm-23/bin/llvm-objcopy}
FLAGS="--target=riscv32 -march=rv32imac_zicsr -mabi=ilp32 -ffreestanding -nostdlib -fno-pic -mno-relax -G0 -Os -Wall -Wextra"
clang $FLAGS -c start.S -o start.o
clang $FLAGS -c main.c -o main.o
ld.lld-23 -T hello.ld start.o main.o -o hello.elf
$OBJCOPY -O binary hello.elf hello.bin
ls -l hello.bin
python3 -c "import binascii; d=open('hello.bin','rb').read(); print('hello.bin', len(d), 'bytes crc32=0x%08x' % (binascii.crc32(d) & 0xffffffff))"
