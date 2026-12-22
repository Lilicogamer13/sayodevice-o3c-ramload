#!/bin/sh
# Build the TinyUSB test payload. TinyUSB is a git submodule in
# ./tinyusb (hathach/tinyusb, pinned); clone this repo with
# --recurse-submodules or run: git submodule update --init
# Override with TUSB=/path/to/tinyusb to use another checkout.
set -e
cd "$(dirname "$0")"
TUSB=${TUSB:-./tinyusb}
clang --target=riscv32 -march=rv32imac -mabi=ilp32 -O1 -ffunction-sections -fdata-sections \
 -msmall-data-limit=0 -fno-pic -nostdlib -nostartfiles -fno-exceptions -fno-unwind-tables \
 -DCFG_TUSB_MCU=OPT_MCU_CH32V307 -Ishim -I. -I$TUSB/src \
 -fuse-ld=lld -Wl,--gc-sections -Wl,-e,_start -Wl,-Map=payload.map -T link.ld -o payload.elf \
 main.c usb_descriptors.c \
 $TUSB/src/tusb.c $TUSB/src/common/tusb_fifo.c \
 $TUSB/src/device/usbd.c \
 $TUSB/src/class/hid/hid_device.c \
 $TUSB/src/portable/wch/usbhs_v1/dcd_wch_usbhs_v1.c
llvm-objcopy -O binary payload.elf payload.bin 2>/dev/null || \
 /usr/lib/llvm-23/bin/llvm-objcopy -O binary payload.elf payload.bin 2>/dev/null || \
 objcopy -O binary payload.elf payload.bin
# Tier trick: code+data is 10844B, which fits the 12K tier, so
# sayo-ramload would jump to 0x2001C000. This payload is linked at
# 0x20016000 (38K tier) and relinking at the 12K tier is not safe:
# .bss ends at offset 11984, leaving only 304B of stack. Padding
# past 12288 forces the tool to pick the 38K tier this is linked
# at. The padding lands in .bss, which _start zeroes anyway.
truncate -s 12304 payload.bin
ls -l payload.bin
