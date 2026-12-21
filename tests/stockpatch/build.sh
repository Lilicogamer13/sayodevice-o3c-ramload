#!/bin/sh
set -eu
cd "$(dirname "$0")"
OBJCOPY=${OBJCOPY:-/usr/lib/llvm-23/bin/llvm-objcopy}
FLAGS="--target=riscv32 -march=rv32imac_zicsr -mabi=ilp32 -ffreestanding -nostdlib -fno-pic -mno-relax -G0 -Os -Wall -Wextra"
clang $FLAGS -c start.S -o start.o
ld.lld-23 -T stockpatch.ld start.o -o stockpatch.elf
$OBJCOPY -O binary stockpatch.elf stockpatch.bin
ls -l stockpatch.bin
python3 -c "import binascii,hashlib; d=open('stockpatch.bin','rb').read(); print('stockpatch.bin', len(d), 'bytes crc32=0x%08x md5=%s' % (binascii.crc32(d)&0xffffffff, hashlib.md5(d).hexdigest()))"
