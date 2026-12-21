#!/bin/sh
set -eu
cd "$(dirname "$0")"
OBJCOPY=${OBJCOPY:-/usr/lib/llvm-23/bin/llvm-objcopy}
FLAGS="--target=riscv32 -march=rv32imac_zicsr -mabi=ilp32 -ffreestanding -nostdlib -fno-pic -mno-relax -G0 -Os -Wall -Wextra"
clang $FLAGS -c start.S -o start.o
clang $FLAGS -c main.c -o main.o
ld.lld-23 -T hello2.ld start.o main.o -o hello2.elf
$OBJCOPY -O binary hello2.elf hello2.bin
ls -l hello2.bin
python3 -c "import binascii,hashlib; d=open('hello2.bin','rb').read(); print('hello2.bin', len(d), 'bytes crc32=0x%08x md5=%s' % (binascii.crc32(d)&0xffffffff, hashlib.md5(d).hexdigest()))"
