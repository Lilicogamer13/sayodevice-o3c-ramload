# O3C v2 stable 1.4.12 RAM-loader stub — build artifacts (offline)

Nothing here has touched a device. Built 2026-12-21 from
`../STABLE_STUB_PLAN.md` + `../AUDIT.md`.

## Artifacts

| File | Size | What |
|---|---|---|
| `stub/stub.bin` | 982 B | RAM-loader stub, linked flash 0x2C400 (limit: trailer at 0x2DF80, 6058 B spare) |
| `patched_stable_1.4.12.bin` | 172032 B | stock stable + hook + stub + MD5, AES-256-CBC re-encrypted; md5 `f9a8bb640538c0eb8ec115f8ef5176aa` |
| `patched_stable_1.4.12.bin.dec` | 172032 B | decrypted form of the above (for diffing) |
| `hello/hello.bin` | 428 B | test payload for RAM 0x2001C000, CRC32 `0x76c0aa0f` |
| `patch.py` | — | patcher + verifier (see below) |

## How it hooks in

Stock USB command handler entry flash 0x84C4 (file 0x44C4) is overwritten
with `jal x0, 0x2C400`. Displaced instructions, verified by capstone on the
stable decrypted image: `c.addi16sp sp,-0x30` (79 71),
`c.swsp s2,0x20(sp)` (4a d0). Stub entry: a0=input ptr, a1=output ptr,
ra intact. If `input[1] != 0xF0`, the stub replays both displaced
instructions verbatim and jumps to 0x84C8 — stock path byte-for-byte
unchanged. If `0xF0`, it handles the subcommand and returns via `jr ra`
(C handler follows the standard ABI, callee-saved regs preserved).
Note: `j 0x84C8` in clang asm assembles PC-relative; entry.S uses
`li t0,0x84C8; jr t0` instead (caught in disassembly, fixed).

## Protocol (exact byte layout)

Vendor HID report; `input[0]` assumed report ID (0x22), `input[1]` command
(= 0xF0 for stub), `input[2]` subcommand. All multi-byte fields little-endian.
The stub zeroes the full 1024 B output buffer, then sets `output[0]` = echo
of `input[0]`, `output[1]` = status (0x00 OK / 0xFF error), `output[2]` =
echo of subcommand. State lives at RAM 0x2001F800 (magic/state/total/crc/
received); payload at 0x2001C000, max 12288 B (to 0x2001F000).

### BEGIN — subcommand 0x01
Request: `[0]=id [1]=F0 [2]=01 [3..6]=total_size u32le [7..10]=crc32 u32le`
(crc32 = IEEE, poly 0xEDB88320, init/xorout 0xFFFFFFFF, over payload[0..total)).
Validates `0 < total <= 12288`, initializes state (state=1 receiving,
received=0). Reply: `output[1]=0`, `[3..6]=total echo`. Bad size: `output[1]=0xFF`.

### DATA — subcommand 0x02
Request: `[2]=02 [3..6]=offset u32le [7..8]=len u16le [9..9+len)=data`
(max ~1015 B/chunk in a 1024 B report; host should use <=1000).
Requires BEGIN first (magic + state=receiving); bounds-checks
`offset+len <= total` (overflow-safe), copies to `0x2001C000+offset`.
`received` tracks the high-water mark max(offset+len); state becomes
2 (ready) when received >= total. Chunks may arrive in any order / repeat.
Reply: `output[1]=0`, `[3..6]=offset echo`, `[7..8]=len echo`. Error: 0xFF.

### JUMP — subcommand 0x03
Request: `[2]=03 [3..6]=entry_offset u32le`.
Requires state != idle, `entry < total`, and CRC32 of payload[0..total)
== BEGIN crc. On any failure: `output[1]=0xFF`, return to stock firmware.
On success: ACK (`output[1]=0`, `[3..6]=entry echo`) is written to the
output buffer first, short busy delay, then cleanup and jump, never returns:
`csrw mstatus,0`, `csrw mie,0`, PFIC IRER 0xE000E180.. (8 words all-ones,
disable all IRQs) + IPRR 0xE000E280.. (clear pending), SysTick CTLR
0xE000F000=0, USBHS CTRL/INT_EN bytes at 0x40023400/01 = 0, TIM2/6/7
CTLR1 CEN=0, DMA1 (7 ch) + DMA2 (11 ch) CCR EN=0, ADC1/2 CTLR2 ADON=0,
mtvec = stub trap loop, gp=0, sp=0x20020000, `fence.i`,
jump `0x2001C000+entry_offset`.

**ACK caveat:** the stock caller presumably transmits the output report
only after the handler returns, and JUMP never returns — so the ACK most
likely never reaches the host. Host must treat USB disconnect (or read
timeout followed by disconnect) as JUMP success, and a 0xFF reply as
failure. If that proves flaky, the fix is a two-step armed JUMP (first
JUMP validates+ACKs+returns, second JUMP actually jumps); not implemented.

### STATUS — subcommand 0x04
Request: `[2]=04`. Reply: `output[1]=0`, `[3]=state` (0 idle / 1 receiving /
2 ready), `[4..7]=total u32le`, `[8..11]=received u32le`,
`[12..15]=expected crc32 u32le`. Before any BEGIN (no magic): state 0, rest 0.
Unknown subcommand: `output[1]=0xFF`, `[2]` echoes it.

## Hello payload

`hello/` linked ORIGIN 0x2001C000 LENGTH 12K. Startup: sp=0x20020000,
gp=__global_pointer$, mtvec=own trap loop, zero .bss (.data needs no copy,
image is already in RAM), call main. Main enables AFIO+GPIOA/B/C clocks
(RCC APB2PCENR 0x40021018 bits 0,2,3,4), configures PC0/PC5/PC6 push-pull
out, PB2/PB10/PB11 open-drain out (stock LED mux, per AUDIT.md), PA6
push-pull out (stock screen DC), then loops walking mux lines + all-on/
all-off with PA6 toggling, uncalibrated delay. Upload with BEGIN
total=428, crc32=0x76c0aa0f, one DATA chunk, JUMP entry_offset=0.

## Build commands

```sh
stub/build.sh    # clang --target=riscv32 -march=rv32imac_zicsr -mabi=ilp32
                 # -ffreestanding -nostdlib -fno-pic -mno-relax -G0 -Os
                 # ld.lld-23 -T stub.ld; llvm-objcopy -O binary
hello/build.sh   # same flags, hello.ld; prints size + CRC32
python3 patch.py # patch + verify; capstone disasm shown if a RISC-V
                 # capstone is importable (/tmp/sayovenv/bin/python has one)
```

## Verification results (patch.py, all passed)

- Stock MD5 reproduced before patching: trailer load=0x4000, size=0x2837C,
  `md5(decrypted[:0x2837C])` == digest at file 0x29FA0. Note size is used
  directly as the file-slice length, **not** size−0x4000 (that variant does
  not match). Stub at flash 0x2C400 is past `size`, outside the MD5 range.
- Stock encrypted file decrypts (AES-256-CBC, zero IV, public key parsed
  as text from o3cpatch.py via ast — code not run, key not printed) to
  exactly the stock .dec.
- Hook site bytes match the expected displaced instructions; stub region
  in stock is all-zero padding.
- Patched MD5 valid per the same formula.
- Diff patched vs stock decrypted: 907 B changed, **only** inside hook
  (4/4 B), stub region (887/982 B differ from zero), MD5 (16/16 B).
- Hook word decodes as `jal x0` to 0x2C400 (capstone prints the raw
  offset 0x23F3C; patch.py decodes and checks the absolute target).
- Stub entry disassembly: cmd check, ra save/call/ret, displaced-insn
  replay (encodings 7179/d04a identical to stock), absolute jump 0x84C8.
- AES roundtrip: decrypt(encrypt(patched)) == patched.
- Stub 982 B < 7 KB; hello 428 B < 12 KB. No gp-relative accesses in stub.

## Assumptions / uncertainties

1. Report format: `input[0]`=report ID, `input[1]`=command, `output[1]`=
   status, 1024 B reports, a0/a1 = in/out pointers — from plan, handler
   callers not traced. If input has no report-ID byte, everything shifts.
2. PFIC: task said disable at 0xE000E480; that range is IPRIOR (priority
   bytes). Audit scan shows stock fw writing IENR 0xE000E100/104/108 and
   IRER 0xE000E184, so stub disables via IRER 0xE000E180 + IPRR 0xE000E280.
3. USBHS cleanup: exact UDEV_CTRL bit layout not pinned from a header;
   stub zeroes CTRL (+0) and assumed INT_EN (+1) bytes at 0x40023400.
   Conservative disconnect attempt, not verified against the CH32V30x RM.
4. DMA2 channel count assumed 11 (CCR stride 0x14 from 0x40020408);
   clearing EN on nonexistent channels writes reserved space, expected
   harmless. TIM/ADC bases are standard CH32V30x.
5. Payload RAM 0x2001C000..0x2001F000 assumed free (plan: no stock refs;
   USB buffers at 0x20013800/0x20019C00, upper extent unverified).
6. Hello pin levels/matrix wiring unpinned; it cycles combos so something
   should blink. PA6 is the fallback probe point.
7. JUMP ACK likely never transmitted (see caveat above).
8. Bootloader accepting the patched image at all is the plan's open risk;
   MD5 is valid and layout mirrors o3cpatch, but v2 bootloader behavior
   is unobserved. WCH-LinkE recovery recommended before first flash.
