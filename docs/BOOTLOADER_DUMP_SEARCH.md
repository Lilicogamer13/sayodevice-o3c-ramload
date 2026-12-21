# O3C bootloader dump search (2026-12-21)

Verdict: **No public dump of Sayo's 16KB HID bootloader (v1 or v2) found.**
One candidate existed but is dead. Search coverage below.

## Sources checked
- GitHub repo search API: o3c bootloader, sayodevice bootloader, o3cpatch,
  sayodevice firmware, o3c firmware dump, sayodevice dump, CH32V305CCT6,
  o3c v2.0. Hits: Vali0004/o3cpatch, PabloReca/sayodevice-midi (A2G2/CH58x),
  PacAnimal/o3c-firmware, qjoly/sayo-open (3x3F/CH57x), WonKey,
  storagebits/sayo-rea. None contain a vendor bootloader dump.
- Gists: site search, no Sayo/O3C firmware gists found.
- HackMD "So you bricked your o3c v2.0 (CH32V305CCT6)" read fully:
  recovery = WCH-LinkE SDI (CLK/DAT/GND/VCC/RST), clear flash, disable
  code protect, flash "O3C Firmware code" zip from Catbox
  (files.catbox.moe/7qdm0e.zip). That link is now **404 / empty reply**
  (verified curl + browser fetch). Contents unknown; likely a full-flash
  recovery image (bootloader+app) since SDI flashing writes from 0x0,
  but unrecoverable now. No backup/dump step in guide.
- PacAnimal/o3c-firmware (open Rust firmware, v1 CH32V307WCU6): README
  explicitly "This repository has no copy of the stock firmware"; first
  install removes read protection (erases flash) and replaces Sayo
  bootloader with own 6KB one. Confirms stock chip is read-protected,
  which explains absence of dumps: dumping requires removing protection,
  which erases the thing you wanted to dump.
- Sayo CDN: old/5 listing + CH32x_firmware.zip central directory inspected
  (range request): only app_*.bin images (172032 B each), config.json,
  upgrade.exe, readme. No bootloader image in old/update/beta bundles.
- Web/forums/Reddit: no O3C flash dump, teardown dump, or bootloader
  disassembly found. rentry O3C resources page exists (community guide);
  one linked recovery package there was not fetched (source failed a
  safety check in tooling).

## WCH ROM bootloader (separate thing)
CH32V20x/30x factory ISP bootrom at 0x1FFF8000 (28KB) is dumped publicly
(EEVblog thread, ch32v307vct6_bootrom.bin, identical across 20x/30x,
BTVER e.g. 02.60, wchisp protocol). This is NOT Sayo's bootloader:
Sayo's is custom code in user flash 0x0-0x4000 (HID, AES/MD5, app at
0x4000), entered via menu/factory recovery. ROM ISP is entered via
BOOT0 pads and is the ultimate recovery path. Sayo bootloader is not
stock WCH ROM code; at most derived from WCH IAP examples (unproven).

## Implications for stub plan
- Cannot diff v1 vs v2 Sayo bootloaders; no bytes available publicly.
- CHECK_FW beyond-MD5 validation, WRITE_DATA RAM-address acceptance,
  EXECUTE_APP fixed-0x4000: all remain unproven from bootloader code.
  Indirect evidence only: o3cpatch flashes patched+MD5-neutered images
  on v1; our stable stub carries valid MD5, strictly more legit.
- Read protection explains dump absence and means Lio cannot dump his
  own bootloader without erasing it. Do not attempt.
- Recovery hierarchy unchanged: factory recovery (Sayo bootloader) ->
  BOOT0 ROM ISP (wchisp) -> WCH-LinkE SDI. Stub plan touches none of
  bootloader region; risk stays as assessed in STABLE_STUB_PLAN.md.
- If a dump is ever needed: ask HackMD author (@ctoze Discord) for
  re-upload of recovery zip; its contents would settle v2 bootloader
  questions and double as SDI recovery image.
