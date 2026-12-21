# sayo host tools — O3C v2 RAM-loader + bootloader flasher

Rust, std-only (no crates, builds offline), Linux hidraw transport.
Two binaries in one crate:

- **`sayo-ramload`** — upload a payload to SRAM through the RAM-loader
  stub (vendor report `0x22`, cmd `0xF0`) and jump to it.
- **`sayo-flash`** — flash a whole firmware image through the stock
  bootloader (report `0x02`). **Dry-run by default**; writes only with
  `--yes-write`.

Context: `../../STABLE_STUB_PLAN.md`. Nothing here has touched a real
device yet; every framing assumption that still needs hardware proof
is listed at the bottom and flagged `NEEDS-ON-DEVICE-CONFIRM` in code.

## Build

```sh
cd ~/workspace/sayodevice/build/host-tools
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release --offline
cargo test --offline
# binaries: target/release/sayo-ramload, target/release/sayo-flash
```

Device-node permission (once, on the machine with the pad plugged in):

```sh
echo 'SUBSYSTEM=="hidraw", ATTRS{idVendor}=="8089", MODE="0660", TAG+="uaccess"' \
  | sudo tee /etc/udev/rules.d/70-sayodevice.rules
sudo udevadm control --reload-rules && sudo udevadm trigger
# then replug the pad
```

## Exact commands

Run from this directory (`build/host-tools/`). Adjust paths if your
images live elsewhere.

### 1. Dry-run proof against the stock stable image (no device touched)

```sh
./target/release/sayo-flash ../../app_O3C_stable_1.4.12.bin --dry-run
```

Expected shape: 172032 bytes, 5376 WRITE_DATA chunks, signed packets
`02 00 00 02` (GET_BOOT_VERSION), `02 01 00 03` (CHECK_FW),
`02 04 00 06` (ERASE_FLASH), WRITE_DATA `02 02 24 <addr u32le> <32 data>
<sum8>`, `02 05 00 07` (VERIFY), `02 03 00 05` (EXECUTE_APP).

### 2. Flash the patched image (real write — bootloader mode first)

Put the pad in bootloader mode (hold knob → Device → Factory recovery
→ Jump to bootloader), keep the stock image handy for recovery, then:

```sh
./target/release/sayo-flash ../patched_stable_1.4.12.bin --yes-write
# if auto-discovery picks the wrong node, pin it:
./target/release/sayo-flash ../patched_stable_1.4.12.bin --yes-write --device /dev/hidraw3
```

The image must be the **encrypted** 172032-byte `.bin` (the bootloader
decrypts on-chip) — never flash a decrypted `.dec`. Any other size is
refused unless `--force-size`. After EXECUTE_APP the pad restarts;
confirm it re-enumerates and reports the expected version before
trusting the stub.

Recovery if a flash goes wrong: stay/re-enter bootloader mode and
reflash stock stable the same way, or use the official web tool's
factory recovery. Worst case is WCH-LinkE (see plan §4).

### 3. RAM-load a hello payload (stub firmware running, app mode)

Payload = raw binary linked at `0x2001C000`, max 12288 bytes, own
startup (sp/gp/mtvec/.bss), initializes clocks/USB/GPIO itself.

```sh
./target/release/sayo-ramload hello.bin --dry-run      # inspect packets first
./target/release/sayo-ramload hello.bin --entry 0      # STATUS→BEGIN→DATA→JUMP
./target/release/sayo-ramload hello.bin --no-jump      # upload+verify only
```

On JUMP the stub ACKs, disconnects USB, and branches; a missing JUMP
reply is treated as success-shaped (payload took over).

## Protocols

### Stub (report 0x22, cmd 0xF0) — fixed spec from the plan

```text
byte0 = 0x22 report ID, byte1 = 0xF0, byte2 = subcommand
0x01 BEGIN   u32le total @3, u32le crc32(IEEE) @7
0x02 DATA    u32le offset @3, u16le len @7, data @9   (1000 B chunks)
0x03 JUMP    u32le entry_offset @3
0x04 STATUS  (no args; sent first as a liveness check)
reply byte1 = status (0x00 OK / 0xFF err); DATA echoes the offset
```

DATA chunks are ACKed individually with up to 3 attempts; the stub
verifies the full-payload CRC32 before jumping, so a partial image is
never executed.

### Bootloader (report 0x02, 64-byte packets)

```text
byte0 = 0x02 report ID, byte1 = cmd, byte2 = payload length N,
bytes 3..3+N = payload, byte 3+N = 8-bit sum of bytes 0..3+N
(report ID included), zero padding to 64.

GET_BOOT_VERSION 0x00   CHECK_FW 0x01   WRITE_DATA 0x02
EXECUTE_APP      0x03   ERASE_FLASH 0x04   VERIFY 0x05 (0x06 in some dirs)
WRITE_DATA payload: u32le address + 32 data bytes (N = 36)
Reply byte1 = status; 3 = error (official tool's failure test).
Info replies: version byte @4, big-endian model code @5..7 (O3C = 4).
```

## Framing evidence

- **Official `upgrade.exe`** (`../../o3cpatch/tools/`, PDB path
  `CH55X_HID_Bootloader\windows\Release\hidtest.pdb`), disassembled:
  64-byte hidapi writes, `[0x02, cmd, len, …]`, checksum loop sums
  `len+3` bytes into `buf[len+3]`, WRITE_DATA = `addr_len` LE address
  bytes + 32 data bytes, sequence erase→write→verify(0x05)→execute
  (0x03), 2000 ms read timeout, failure iff reply status `rx[1] == 3`,
  model code from `rx[5..7]` big-endian. It also shows the app-mode
  jump-to-bootloader packets (`02 04 02 72 96 …`, then `02 ff 02 72 96
  …`) — not implemented here; use the knob menu instead.
- **WonKey** (github.com/wimpysworld/WonKey, `wiki/protocol.md`):
  bootloader report `0x02`, 64-byte packets, 8-bit sum checksum
  including report ID, signed constants `02 00 00 02` / `02 01 00 03`,
  32-byte WRITE_DATA chunks, a hardware-verified full flash on a 2x3P
  (directory 12, 2026-11-09), and the note that manifest `hid_checksum`
  gates only WRITE_DATA signing in the current web tool (WRITE loop is
  in `sayo_lib_rs_bg.wasm`); other commands are always signed.
  Directory 5 sets `hid_checksum: 1`, so WRITE_DATA is signed here —
  same as the older `upgrade.exe`, which signs everything.
- **Official web tool** (`../../cdn/main.dart.js`): parses config.json
  (`vid/pid/pid2/boot_info_addr/addr_len/addr_byte_order_be/
  encrypt_flag/hid_checksum/hid_err_for_size/erase_flash/cmd`) but
  never reads `ERASE_FLASH` from `cmd` — erase is a fixed step.
- **config.json** (directory 5, `../../cdn/config_sayodevice_update.json`):
  vid 32905 = 0x8089, pid 5, pid2 9, boot_info_addr 16320 = 0x3FC0,
  addr_len 4, addr_byte_order_be 0, encrypt_flag 0, erase_flash 1,
  hid_checksum 1, hid_err_for_size 0, cmd map as above, O3C
  model_code 4.
- **sayo-rea** (github.com/storagebits/sayo-rea): a real O3C on fw
  1.4.12 enumerates `8089:0009` in app mode with vendor reports
  `0x02` (64 B), `0x21` (64 B), `0x22` (1024 B) — hence the PID
  ambiguity below.

## Assumptions — NEEDS-ON-DEVICE-CONFIRM

1. **WRITE_DATA address base = file offset (0-based).** `upgrade.exe`
   sends offsets starting at 0, not `0x4000 + offset`; the bootloader
   evidently adds the app base itself (image trailer load_addr
   0x4000). Default `--addr-base 0` mirrors the official tool.
   `--addr-base 0x4000` exists if hardware proves otherwise. This is
   the single most important thing the first (stock-image) flash
   confirms.
2. **PID ambiguity.** Config says app pid 5 / bootloader pid2 9, but
   the O3C app enumerates as 8089:0009. Discovery accepts both PIDs
   and scores by report descriptor (0x22 vs 0x02/usage-page 0xFFA0)
   and product name ("Bootloader"). If it picks wrong, `--device`
   overrides. WonKey likewise notes pid2 values for directories 2–5
   are unconfirmed on hardware; only directory 12 (keeps its app PID,
   product "Bootloader") is capture-confirmed.
3. **Stub report length 1025** (report ID + 1024-byte payload).
   `--report-len 1024` if the stub/device wants 1024 total. DATA
   chunks (1000 B) fit either way.
4. **Stub DATA reply offset echo at bytes 3..7**, subcommand echo at
   byte 2. Host accepts an all-zero echo; only an explicit mismatch
   triggers retry. STATUS reply payload layout is logged raw, not
   parsed beyond the status byte.
5. **VERIFY = 0x05, empty payload** (config.json + upgrade.exe).
   `--verify-cmd 0x06` if the v2 bootloader wants the alternate.
   What VERIFY actually checks on v2 (MD5? model_code? size?) is
   unproven — plan §5 risk 1.
6. **boot_info_addr 0x3FC0 is not sent on the wire** (upgrade.exe
   never transmits it); treated as bootloader-internal metadata.
7. **Reply statuses other than 0/3** are printed, not fatal, mirroring
   upgrade.exe. GET_BOOT_VERSION returning nonzero in bootloader mode
   is expected (that is how upgrade.exe distinguishes the modes).
8. **Erase/write timing**: 2000 ms reply timeout per packet as in
   upgrade.exe; `--timeout-ms` to raise it if erase is slower.
9. **Image flashed as-is** (AES-encrypted CDN format; bootloader
   decrypts). `encrypt_flag: 0` in config is assumed to mean "no
   extra host-side encryption step", consistent with upgrade.exe
   streaming the file unchanged.

## Layout

```text
src/lib.rs        VID/PID constants, hex/number helpers
src/crc32.rs      CRC-32 IEEE (compile-time table)
src/stub.rs       RAM-loader packet framing + reply parse
src/boot.rs       bootloader packet framing + reply parse (evidence in docs)
src/hidraw.rs     sysfs discovery + hidraw write/poll/read transport
src/bin/sayo-ramload.rs
src/bin/sayo-flash.rs
```

Tests (`cargo test`, 15 tests, no device access): CRC32 known vectors,
BEGIN/DATA/JUMP/STATUS layout, chunk splitting (incl. 12 KiB → 13
chunks), bootloader signed constants, WRITE_DATA framing + checksum,
image chunking/padding (172032 → 5376), reply parsing, uevent parsing,
report-descriptor sniffing, discovery scoring.

Auto-resize (v3): payloads <=12288 B link 0x2001C000, up to 38912 B
link 0x20016000. Tool negotiates via STATUS window tail, falls back
to 12288 B cap on old stub.
