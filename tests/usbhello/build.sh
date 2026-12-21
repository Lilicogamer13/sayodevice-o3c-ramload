#!/bin/sh
set -eu
cd "$(dirname "$0")"
OBJCOPY=${OBJCOPY:-/usr/lib/llvm-23/bin/llvm-objcopy}
FLAGS="--target=riscv32 -march=rv32imac_zicsr -mabi=ilp32 -ffreestanding -nostdlib -fno-pic -mno-relax -G0 -Os -Wall -Wextra"
clang $FLAGS -c start.S -o start.o
clang $FLAGS -c main.c -o main.o
ld.lld-23 -T usbhello.ld start.o main.o -o usbhello.elf
$OBJCOPY -O binary usbhello.elf usbhello.bin
ls -l usbhello.bin
python3 -c "import binascii,hashlib; d=open('usbhello.bin','rb').read(); print('usbhello.bin', len(d), 'bytes crc32=0x%08x md5=%s' % (binascii.crc32(d)&0xffffffff, hashlib.md5(d).hexdigest()))"
