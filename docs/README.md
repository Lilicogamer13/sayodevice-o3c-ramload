# O3C v2 RAM-loader system (offline build, 2026-12-21)

Goal: temp-boot custom firmware from SRAM on Lio's O3C v2 (CH32V305CCT6)
without reflashing. One patched stable flash installs a tiny HID loader
stub; after that, payloads upload to RAM and jump. Unplug = stock again.

Nothing in this build has touched a device. Lio flashes stock stable
1.4.12 himself via the official tool first.

## Pieces

| Piece | What |
|---|---|
| `stub/` | RISC-V stub (982 B) linked flash 0x2C400; hooks USB handler entry 0x84C4, replays displaced insns for stock cmds, handles cmd 0xF0 |
| `patch.py` | inserts hook+stub into decrypted stable, fixes MD5 trailer, re-encrypts AES-256-CBC, self-verifies |
| `patched_stable_1.4.12.bin` | 172032 B flashable image, md5 f9a8bb640538c0eb8ec115f8ef5176aa |
| `host-tools/` | Rust crate (std-only): `sayo-flash` (bootloader flasher), `sayo-ramload` (payload uploader) |
| `tests/diag/` | diag2 jump-back proof payload (proven on device) |

Detail: `README-firmware.md` (stub protocol/build), `host-tools/README.md`
(host usage/framing evidence). Background: `../STABLE_STUB_PLAN.md`,
`../AUDIT.md`, `../BOOTLOADER_DUMP_SEARCH.md`.

## Protocol (stub, vendor HID report 0x22)

byte0 report id, byte1 cmd 0xF0, byte2 subcommand, LE fields.
Reply byte1 status 0x00 OK / 0xFF err, byte2 sub echo.

- BEGIN 0x01: u32 total @3, u32 crc32 @7 (<=12288 B payload)
- DATA 0x02: u32 offset @3, u16 len @7, data @9; ACK echoes offset+len
- JUMP 0x03: u32 entry_offset @3; CRC verify, cleanup, jump
  0x2001C000+entry, never returns (host: disconnect = success)
- STATUS 0x04: state/total/received/crc

Payload contract: linked 0x2001C000, own startup (sp/gp/mtvec/.bss),
inits clocks/USB/GPIO itself. Max 12KB.

## Test sequence (in order, stop on any surprise)

0. Lio: flash stock stable 1.4.12 via official tool. Confirm
   bcdDevice 0x090c (lsusb -v) and green-key bug gone.
1. Proof our flasher on known-good image: enter bootloader
   (knob -> Device -> Factory recovery -> Jump to bootloader), then
   reflash UNMODIFIED stock stable:
   `sayo-flash app_O3C_stable_1.4.12.bin --dry-run` (inspect), then
   `sayo-flash app_O3C_stable_1.4.12.bin --yes-write`
   Device must boot stock normally after. This proves framing,
   addr-base 0, VERIFY semantics on v2 with zero patch risk.
2. Flash patched image same way:
   `sayo-flash patched_stable_1.4.12.bin --yes-write`
   Device must boot and behave as stock (keys/knob/screen/config).
   CHECK_FW/VERIFY rejecting it = safe failure, reflash stock.
3. RAM-load diag2:
   `sayo-ramload tests/diag/diag2.bin --dry-run`, then `sayo-ramload tests/diag/diag2.bin`
   Expect re-enumeration as stock (payload jumps back to stock reset).
4. STATUS sanity anytime: ramload does STATUS first automatically.

## Recovery

- App hangs / stub misbehaves: unplug, replug; if app won't boot,
  factory recovery (bootloader untouched, 0x0-0x4000) reflashes
  stock stable via official tool.
- Bootloader unreachable: BOOT0 ROM ISP (wchisp), then WCH-LinkE SDI
  (v2 brick guide). WCH-LinkE in hand before step 2 is recommended
  insurance, not a hard requirement.

## Risks / assumptions needing on-device confirmation

1. v2 bootloader accepting patched image (valid MD5, o3cpatch-mirrored
   layout; never observed on v2). Step 1/2 sequence isolates this.
2. WRITE_DATA addr base: official upgrade.exe sends file offsets from
   0 (bootloader adds app base); default --addr-base 0 mirrors it.
   Step 1 confirms.
3. Stub report layout input[0]=id, input[1]=cmd, output[1]=status;
   report length 1025 (ID+1024), --report-len 1024 fallback.
4. JUMP ACK may never transmit (handler never returns); host treats
   disconnect as success. Two-step armed JUMP is the fix if needed.
5. USBHS cleanup register bits assumed (CTRL/INT_EN zeroed);
   PFIC disable via IRER 0xE000E180 (stock fw evidence).
6. Payload region 0x2001C000+12KB vs DMA buffers unverified
   beyond no-refs scan. (LED test payloads were removed: they
   never lit on device, LED path still unresolved.)
7. PID ambiguity app 5 vs 9: discovery scores by descriptor/name,
   --device overrides.

## Rebuild

- Stub/diag: `firmware/stub/build.sh`, `tests/diag/build.sh` (clang riscv32).
- Patched image: `python3 patch.py` (self-verifying).
- Host tools: `cd host-tools && cargo build --release --offline &&
  cargo test --offline` (15 tests).

## Auto-resize window (protocol v3, 2026-12-21)
BEGIN total selects tier: <=12288 B at 0x2001C000 (compat, existing
payloads unchanged), 12289..38912 B at 0x20016000 (link large payloads
there; above stock heap paint end 0x20015100, state at 0x2001F800).
STATUS reply tail reports proto ver/window base/max/state; BEGIN reply
confirms selected base. Old stub (short STATUS) = 12288 B cap, tool
errors with reflash hint. Requires flashing v3 patched firmware.

## Protocol v4: framebuffer clobber + VERIFY/repair (2026-12-21)
25740 B upload CRC-mismatched after 3 passes. Root cause: payload
window overlaps stock screen framebuffers (160x80 RGB565 = 25600 B
ping-pong at 0x20013800/0x20019C00, covering 0x20013800..0x20020000
incl. stub state). Periodic redraw clobbers payload/state; moving
the large base higher does not escape framebuffer B, so base/max
unchanged (0x20016000, 38912 B, no relink). v4 stub: BEGIN quiesces
stock (TIM2/6/7, DMA1/2, ADC, SysTick off; LED sleep; screen-busy)
and VERIFY (sub 0x05) returns per-1KiB-block CRC32s; tool re-sends
only clobbered blocks, iterating (<=20 rounds) until resident image
matches, then JUMPs. DATA allowed after READY for repairs. Screen/
LEDs freeze during upload; replug/JUMP recovers. New tool + v3 stub
falls back to old behaviour. Requires flashing v4 patched firmware.

## Protocol v5: BEGIN timeout fix (2026-12-21)
On device, v4 STATUS replied (window v4) then BEGIN timed out
(1999 ms), screen frozen with stock numbers, app.bin never jumped.
Cause: v4 BEGIN quiesced SysTick + TIM2/6/7 + all DMA1/2 + ADC1/2
before replying. Handler runs in USB ISR (0x10412 -> 0xA5BA ->
0x84C4), reply TX is flag-driven, TIM6 task paces USB reports, and
SysTick is the stock delay busy-wait (poll SR bit0; zeroing CTLR
mid-delay hangs main forever). v5: BEGIN does no quiesce (reply
first, host retries BEGIN idempotently on timeout); minimal
quiesce deferred to DATA offset 0, touching only screen-busy flag,
LED sleep, and DMA1 CH3 (screen SPI TX DMA, stock flush setup
zeroes its CCR too) + CH3 flag clear. SysTick/TIM/other DMA/ADC
untouched. VERIFY/repair unchanged and remains the guarantee.
Requires flashing v5 patched firmware; no relink (0x20016000).

## Protocol v6: screen-gate quiesce (2026-12-21)
On device, v5 VERIFY/repair did not converge in 20 rounds: CPU
redraw still clobbered payload/state, and v5's screen-busy flag
polarity was inverted. Redraw audit (stable disasm): main loop
0xBD0E skips redraw entirely if flags word gp-0x564 (0x20000894)
bit1 is clear; if set, draw slice 0x124CC (sole caller 0xBD38)
writes fb 0x20019C00, then memcpy 25600 B to 0x20013800 + flush
0x12E14. Init sets flags |= 6; syscmd 0xBE28/0xBE3A toggles bit1
(screen on/off). Flush runs only if busy byte 0x20000621 is
nonzero (DMA ISR sets it on completion), so v5 setting it = 1
enabled flushes. TIM6 task 0x81DC also dispatches queued OUT
reports to the stub handler (0x82B4; why v4 killing TIM6 wedged
BEGIN) and produces 0x21 reports (queue len 0x200007DD) / 0x22
screen-stream chunks (enable 0x20000808) into the shared reply
buffer. v6 quiesce = flag writes only, safe on BEGIN, re-asserted
on every DATA/VERIFY: flags &= ~2, busy = 0, LED sleep, 0x21
queue len = 0, 0x22 enable = 0, DMA1 CH3 off + flag clear.
SysTick/TIM/USB untouched. One in-flight slice/memcpy at BEGIN
may still clobber once; VERIFY/repair then converges (tool now
logs clobbered-block trend, merges contiguous repair runs, and
prints quiet 10%-milestone progress when piped). Requires
flashing v6 patched firmware; no relink (0x20016000). Screen/LEDs
freeze during upload; replug/JUMP recovers.

## Protocol v7: XL tier, ~50 KB cap (2026-12-21)
Lio asked for ~50 KB. With redraw gated (v6) both framebuffers
are dead RAM during upload, so v7 reclaims them: XL tier base
0x20013800 (fb A start = stock stack top; stack grows down from
there, payload at/above it, no overlap), stub state shrinks to
top 256 B at 0x2001FF00, max payload 50944 B. Tiers by size:
<=12288 @0x2001C000, 12289..38912 @0x20016000 (app.bin 25740
unchanged, no relink), 38913..50944 @0x20013800 (link XL
payloads there). STATUS reports base 0x20013800/max 50944/state
0x2001FF00; BEGIN confirms tier base; tool refuses XL payloads
on pre-v7 stubs with a reflash hint. Caveat: XL range includes
stock heap paint (..0x20015100); a stock malloc mid-upload could
clobber low XL bytes, VERIFY/repair covers it. Over 50944 B
needs a bootstrap/second stage. Requires flashing v7 patched
firmware (includes v6 screen gate).

## v8 (2026-12-21)
VERIFY flat 25-26/26 on v7: runtime redraw gate did not stop
clobber. Patched firmware redirects draw-slice/memcpy/flush calls
(0xBD38/0xBD58/0xBD5C) to stub gate trampolines: skipped
only while stub state active (BEGIN..JUMP/ABORT/replug),
screen normal otherwise. Stub READ subcommand 0x06
diagnostics; tool refuses large payloads on proto<6, aborts
early on flat trend with readback diagnostics.
