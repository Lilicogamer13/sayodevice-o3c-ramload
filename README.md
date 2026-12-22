# sayodevice-o3c-ramload

Run custom code on a SayoDevice O3C v2 without flashing it every time.

You flash one patched copy of the stock stable 1.4.12 firmware, once.
After that, payloads and modified stock firmware upload over HID and
run from RAM. Unplug it and it is stock again. That is the whole
point: if your experiment crashes, you replug, you do not unbrick.

Proven on my O3C v2 (CH32V305CCT6): a 25,740 byte from-scratch custom
firmware temp-booted from RAM, plus modified-stock diffs with
`--firmware`. Payload cap is 50,944 bytes in the largest tier.

Warnings, read these first:
- This is for the O3C v2. The old o3cpatch image from Dec 2024 bricks
  v2 hardware, do not flash that.
- The first flash is still a flash. I cannot make that part safe for
  you, only everything after it.
- Your screen, LEDs and config are stock until your payload runs.
  The screen only pauses while a payload is uploading.

## How it works

The patched firmware is stock stable 1.4.12 with a small stub added
in free padding, hooked into the USB HID handler. Nothing stock
moves, so stock addresses stay valid. The stub speaks HID report
0x02, command 0xF0: BEGIN / DATA / VERIFY / JUMP / STATUS / ABORT.

Payload tiers, picked automatically by size:

| size | link address |
|---|---|
| up to 12,288 B | `0x2001C000` |
| up to 38,912 B | `0x20016000` |
| up to 50,944 B | `0x20013800` |

Link your payload at the tier address for its size. Bigger than
50,944 bytes is bootstrap territory: load a small loader first,
have it pull the rest.

The payload binary only works if its code starts at file offset 0,
or any padding before the code is NOPs. The stub jumps to the start
of the uploaded binary, it does not skip a header or padding for
you. Zero padding is not a NOP sled on RISC-V, `0x0000` is an
illegal instruction, so a zero-padded binary crashes immediately
instead of sliding into the code. Check with `xxd your-payload.bin
| head`: code should start right away, no leading zeros.

A binary linked for flash at `0x4000` (the normal app address,
after the 16KB bootloader) can sometimes temp-boot from RAM, but
only if its startup is position-independent enough to set up its
own stack, vectors and `.data` without absolute pointers back into
`0x4000`. If it has absolute rodata or function pointers into the
flash range, those will point at stock flash, not your RAM copy.
Linking at the RAM tier base above is the reliable way.

The large tiers overlap the two screen framebuffers (25,600 bytes
each), so the stub gates screen redraw off only while an upload is
active, and the host tool VERIFYs block CRCs and re-sends anything
that got clobbered before it jumps. Screen is normal the rest of
the time.

## Build

Needs: clang + ld.lld + llvm-objcopy (riscv32), cargo, python3,
openssl.

```
./build.sh
```

That builds the stub, the test payloads and the host tools into
`built/`. The patched firmware image additionally needs a decrypted
stock stable 1.4.12 image and the public o3cpatch key source:

```
STOCK_DEC=/path/to/app_O3C_stable_1.4.12.bin.dec ./build.sh
```

No stock or patched firmware binary is included in this repo.
Download stock 1.4.12 from sayodevice.com yourself.

## Use

Flash the patched firmware once, through sayodevice.com dev mode
select-local-bin, with the `built/patched_stable_1.4.12.bin` you
built above.

Then RAM-load a payload:

```
sudo ./built/sayo-ramload your-payload.bin
```

Or temp-boot a modified stock firmware. The tool diffs it against
stock stable 1.4.12 and applies only the differences in RAM,
nothing is flashed:

```
sudo ./built/sayo-ramload --firmware modified.bin
```

`--dry-run` prints the diff report without touching the device.

## Layout

- `firmware/` stub source and `patch.py`, the offline patcher
- `tools/` Rust host tools: `sayo-ramload`, `sayo-flash`
- `tests/` proven payloads only: diag (diag2 jump-back proof),
  firmware-diff(kinda works it doesnt crash),
  tinyusb (TinyUSB HID device, enumerates as ThisIsCustom
  2525:2626, proven on device 2026-12-22)
- `docs/` audit notes, stub plan, bootloader dump search

## Recovery

Replug returns to stock+stub after any RAM payload. To remove the
stub entirely, flash stock stable 1.4.12 again through dev mode.
The 16KB bootloader is never modified.

## Credits

o3cpatch for the public firmware format details. PacAnimal's
o3c-firmware was the from-scratch test payload that proved the
large tier on real hardware.
