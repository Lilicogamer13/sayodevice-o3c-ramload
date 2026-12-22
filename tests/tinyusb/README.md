# tinyusb test: ThisIsCustom 2525:2626

RAM-only payload using [TinyUSB](https://github.com/hathach/tinyusb)
(CH32V305/V307 USBHS driver, `usbhs_v1`) that enumerates as a USB
HID device named `ThisIsCustom`, VID `2525`, PID `2626`.

Proven on device 2026-12-22 on an O3C v2 (CH32V305CCT6):
ramloaded with `sayo-ramload payload.bin`, it showed up in `lsusb`
as 2525:2626 ThisIsCustom. No flashing, replug recovers stock.

HID generic in/out, echoes OUT reports back to IN. Polling design:
the stub cleanup disabled PFIC interrupts but left clocks and the
USB PHY as stock configured them, so the main loop polls the USBHS
`INT_FG` register and calls `tud_int_handler(0)` + `tud_task()`.
No mtvec/PFIC re-enable needed, no flash writes.

## Build

TinyUSB is not vendored here. Clone it into `./tinyusb`, pinned
to the commit this was proven with:

```
cd tests/tinyusb
git clone https://github.com/hathach/tinyusb.git tinyusb
git -C tinyusb checkout ab719fa1da621975644a8d548ffe39433bc8d780
./build.sh
```

Needs clang + ld.lld + llvm-objcopy (riscv32). Or point `TUSB` at
your own TinyUSB checkout: `TUSB=/path/to/tinyusb ./build.sh`.

Note the `-O1`: with clang 23, `-Os`/`-Oz`/`-O2` optimized the
TinyUSB event path into a trap and garbage-collected the
descriptors (no ThisIsCustom in the binary). `-O1` is verified.

## The padding tier trick

Linked at `0x20016000` (the 38K tier), code at file offset 0.
Code+data is only 10,844 bytes, which fits the 12K tier, so
`sayo-ramload` would jump to `0x2001C000` instead: wrong base, no
enumeration (that is exactly how the first attempt failed).

Relinking at the 12K tier is not safe either: `.bss` ends at
offset 11,984, leaving only 304 bytes of stack in that tier.

So `build.sh` pads `payload.bin` to 12,304 bytes. Past 12,288 the
tool picks the 38K tier this is linked at, and the padding lands
in `.bss`, which `_start` zeroes anyway. If you change the code
and it grows, keep an eye on which tier the size lands in versus
the link address in `link.ld`.
