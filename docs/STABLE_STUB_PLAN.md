# O3C v2 RAM-loader stub — stable 1.4.12 plan (offline, nothing flashed)

Target: Lio's O3C v2.0 (CH32V305CCT6, 128KB SRAM), currently nightly 1.4.62.
Decision: build stub on **stable 1.4.12**; Lio flashes stock stable himself via
official tool first. No device writes in this plan's prep phase.

## 1. Image identity (verified 2026-12-21)

Channel mapping from official web tool JS (app.sayodevice.com main.dart.js):
base `https://sayodevice.com/firmware/` (or dl.sayobot.cn mirror),
stable = `update/`, nightly = `beta/`. Model dir `5`, O3C model_code 4.

| Image | Source | config version | md5 (encrypted file) |
|---|---|---|---|
| stable 1.4.12 | sayodevice.com/firmware/update/5/firmware/app_O3C.bin | 2316 | 0416162c998701b0d71566fc6f01694c |
| nightly 1.4.62 | sayodevice.com/firmware/beta/5/firmware/app_O3C.bin | 2366 | efe9ffd1abb17471881a7c43e52ef025 |
| app_O3C_current.bin (prior audit) | tc1 CDN | 2366 | efe9ffd1… = **nightly, byte-identical** |
| old 20241208 | tc1 firmware/old/5 | 125 | ee5695d5… (o3cpatch target, v1 brick risk) |

Notes:
- tc1.sayobot.cn:25225 mirror has update/ == beta/ (both 2366/nightly).
  Do NOT use tc1 for stable; sayodevice.com update/ is the real stable.
- Version encoding: 2316 = 0x90C, 2366 = 0x93E (0x900 + patch; nightly
  bcdDevice 0x093e matches). Stable bcdDevice should read 0x090c after flash —
  easy confirmation Lio is on the right image before stub flash.
- Both images 172032 B, AES-256-CBC, public key from o3cpatch.py text,
  IV zero. Decrypted: app_O3C_stable_1.4.12.bin.dec.
- Trailer at flash 0x2DF80 (file 0x29F80): load_addr 0x4000, size/end
  0x2837C (stable) / 0x288E4 (nightly), build timestamp
  (stable 2026-01-16, nightly 2026-11-02), MD5 at 0x2DFA0.
- **MD5 formula cracked**: md5(decrypted[:size]) — verified both images.
  Patched image can carry a *valid* MD5; o3cpatch's neuter (size=0 +
  empty-md5) is unnecessary. Stub code placed past `size` in padding is
  outside MD5 range, same layout o3cpatch already proved flashes fine.

## 2. Stable offset table (disassembly-verified, capstone RV32C)

Flash image loads at 0x4000; file offset = flash − 0x4000.

| Item | Stable 1.4.12 | Old 20241208 (ref) | Evidence |
|---|---|---|---|
| Reset vector | 0x4000: `j 0x14AB8` | `j 0x4F8C` | insn 0x2B91006F decoded |
| Startup (handle_reset_orig) | 0x14AB8 | 0x4F8C | auipc gp/sp, .data copy, .bss clear, csrw 0x3008/0x2052 |
| gp / sp init | gp=0x20000DF8, sp=0x20013800 | gp=0x20000E00, sp=0x20020000 | auipc+addi decode |
| .data | LMA 0x2BC14 → VMA 0x20000000..0x20000768 | — | startup copy loop bounds |
| .bss | 0x20000770..0x2000EF0C | — | startup clear loop bounds |
| USB cmd handler entry | **0x84C4** | 0xA440 | prologue addi16sp −0x30, saves s0–s8/ra; a0=input, a1=output |
| Handler ret epilogue | 0x8508 | 0xA492 | restore s0–s8/ra, jr ra |
| cmd==0x4F check (o3cpatch hook analogue) | 0x85B4 | 0xA8EA | `addi a4,zero,0x4F; bne a5,a4; lbu a4,2(a0) cmp 2; lbu 3(a0) cmp 0x72; lbu 4(a0) cmp 0x96` |
| Fail path | 0x8578 `li a5,-1` → 0x8B60 store output[1] → ret | 0xA4BA | dispatch fallthrough |
| Code/rodata end (`size`) | 0x2837C | 0x284C4 | trailer size field |
| Free flash padding | **0x2C37C..0x2DF80 (0x1C04 B)** | 0x2C4C0.. | zero-run scan; trailer at 0x2DF80 |
| Stub flash base (proposed) | 0x2C400 (aligned, inside padding) | 0x2C4D0 | o3cpatch precedent |
| USB buffers RAM | 0x20013800, 0x20019C00 | — | lui 0x20014−0x800, lui 0x2001A−0x400 |
| Payload RAM (proposed) | **0x2001C000..0x2001F000 (12KB cap)** | same base | no lui refs to 0x2001C–0x2001F in stable; o3cpatch custom RAM |
| Stub state/stack RAM | 0x2001F800..0x20020000 (2KB) | — | above payload cap |
| Heap base word (curbrk_init) | **absent** (no 0x2001C000 word in image) | 0x2C430 | word scan; stable heap/stack share 0x2000EF0C..0x20013800 |

RAM map summary (stable): .data/.bss →0x2000EF0C, heap+stack →0x20013800,
USB buffers 0x20013800/0x20019C00, payload 0x2001C000+, stub state top 2KB.

## 3. Stub design

### Hook point choice
Patch handler **entry 0x84C4** (not the 0x85B4 cmd check):
- Dispatch rejects cmd >0xEF before 0x85B4, so a new cmd 0xF0 would never
  reach an o3cpatch-style hook. Entry hook sees every report first.
- Overwrite 4 bytes at 0x84C4 (`c.addi16sp sp,-0x30; c.swsp s2,0x20(sp)`)
  with `j stub`. Stub: if input[1] != 0xF0, replay the two displaced
  instructions and `j 0x84C8` (stock path untouched, all cmds preserved).
  If 0xF0, handle and `jr ra` (ra intact at entry; a0=input, a1=output).
- No reset-vector patch, no heap patch: stub is freestanding asm/C in flash
  padding, state at fixed RAM 0x2001F800 initialized by BEGIN. One patch
  site + stub + MD5 recompute is the entire diff from stock stable.

### Protocol (vendor HID report 0x22, 1024B; input[0]=report id?)
Input layout follows stock handler: input[1] = command byte.
- `F0 01 <total_size:u32le> <crc32:u32le>` BEGIN — validate size ≤12KB,
  zero state, reply output[1]=0x00 OK / 0xFF err.
- `F0 02 <offset:u32le> <len:u16le> <data…>` DATA — bounds-check
  offset+len ≤ total, memcpy to 0x2001C000+offset, ACK output[1]=0x00,
  echo offset. ~1000 B/chunk → 12KB in 13 reports.
- `F0 03 <entry_offset:u32le>` JUMP — verify CRC32 of payload, reply OK,
  then cleanup + branch (host expects disconnect, no reply read needed;
  send ACK first, small delay, then jump).
- `F0 04` STATUS — return state (idle/receiving/ready, bytes received).
Checksum: CRC32 (hardware CRC peripheral exists, or table-less software —
12KB is trivial). Per-chunk ACK + final CRC = never execute partial image.

### Pre-jump cleanup (stub, interrupts off first)
1. `csrw mstatus, 0` (clear MIE/MPIE), PFIC: disable all IRQs
   (IRER 0xE000E480..), clear pending.
2. SysTick CTLR (0xE000F000) = 0.
3. USBHS (base 0x40023400, lui 0x40023 refs verified): disable device
   pull-up / set UDEV_CTRL reset so host sees clean disconnect.
4. Stop TIM2/TIM6/TIM7 (CTLR1 CEN=0), DMA1/DMA2 channels CCR EN=0,
   ADC1 off. (Exact regs from CH32V30x reference manual at build time.)
5. Set sp = 0x20020000 (top of SRAM; payload may reset), gp = payload's,
   mtvec = payload vector table (payload startup does this first thing;
   stub sets mtvec to a stub trap loop before jump as belt-and-braces).
6. `fence.i`, jump 0x2001C000+entry_offset. Never returns.
Payload contract: linked at 0x2001C000, own startup (sp/gp/mtvec/.bss),
initializes clocks/USB/GPIO itself — same as cold boot minus bootloader.

### Size estimate
Handler+protocol+CRC+cleanup in asm/C: ~400–700 B. Padding is 0x1C04 B.
Fits with >6KB spare. Host tool: **Rust** (Lio's choice — Go for
networking, Rust for low-level): `sayo-ramload` using hidapi crate or raw
hidraw, BEGIN/DATA/JUMP with ACK wait + retry. Stub: RISC-V asm/C,
riscv64-unknown-elf-gcc -march=rv32imac_zicsr -mabi=ilp32, linker script
FLASH ORIGIN 0x2C400.

### Image build (offline, scripted, verifiable)
1. Decrypt stock stable, patch 0x84C4 j, inject stub at 0x2C400.
2. Recompute MD5 = md5(image[:0x2837C]), write trailer 0x2DFA0.
   (Size field unchanged; stub outside MD5 range like o3cpatch.)
3. Re-encrypt AES-256-CBC public key. Verify: decrypt roundtrip, diff
   vs stock = hook 4B + stub region + MD5 16B only.

## 4. Flashing path + recovery

- Official web tool only flashes CDN images — cannot flash patched file.
- Bootloader HID protocol (config.json cmd map + WonKey docs):
  GET_BOOT_VERSION 0x00, CHECK_FW 0x01, WRITE_DATA 0x02 (32B chunks,
  4B addr, addr_len=4, little-endian), EXECUTE_APP 0x03, ERASE_FLASH 0x04,
  VERIFY 0x05; boot_info_addr 0x3FC0, hid_checksum=1, erase_flash=1,
  vid 0x8089 pid 5 (app) / pid2 9 (bootloader).
- Host flasher needed (Rust, same tool or subcommand): enter bootloader
  (knob → Device → Factory recovery → Jump to bootloader, or cmd 0x4F
  sequence input[1]=0x4F,[2]=2,[3]=0x72,[4]=0x96 in the s2-mode path),
  erase, WRITE_DATA whole 172032B image at 0x4000, VERIFY, EXECUTE_APP.
  o3cpatch's upgrade.exe proves this path but is Windows/finicky; a Rust
  flasher we control + log is preferable. Protocol details (packet framing,
  checksum byte, verify semantics) must be pinned from WonKey docs /
  web-tool JS before first write — open item below.
- Recovery: bootloader (0x0–0x4000) untouched by stub image; factory
  recovery reflashes stock stable via official tool. Worst case remains
  WCH-LinkE SDI (v2 brick guide) — recommend having one before first
  patched flash, since v2 bootloader behavior is the unproven variable.

## 5. Risks / open questions

1. **v2 bootloader vs patched image**: MD5 valid + layout mirrors o3cpatch,
   but v2 (305CCT6) bootloader has never been observed accepting a patched
   image. CHECK_FW/VERIFY may check more than MD5 (model_code? size?).
   Mitigation: WCH-LinkE in hand; first flash is the test.
2. Bootloader WRITE_DATA framing/checksum exact bytes — pin from docs/JS.
3. Report format: confirm input[0] is report ID 0x22 and output report
   length host must read; confirm handler a2 = length (callers not traced).
4. Payload region upper bound: buffers at 0x20019C00 may extend past
   0x2001A000 for other endpoints; 0x2001C000 base + 12KB cap is
   conservative but unverified against DMA descriptors.
5. Stable sp=0x20013800 (not top of RAM) — heap/stack sizing differs from
   old fw; stub must not assume old RAM layout beyond table above.
6. After Lio flashes stock stable: confirm bcdDevice 0x090c + green-key
   bug gone before building final patched image from this exact file.
