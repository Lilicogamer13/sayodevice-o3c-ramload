# O3C firmware GPIO/peripheral audit (offline, read-only)

Images: app_O3C_old_20241208.bin.dec (size field 0x284c4, load 0x4000),
app_O3C_current.bin.dec (size 0x288e4). Decryption verified with openssl
AES-256-CBC, key read from o3cpatch.py text. No code from o3cpatch run.
Disassembly: capstone RV32C linear sweep (old_dis.txt / cur_dis.txt).

## Old (20241208) GPIO usage
- Main init 0x4432: APB2 clocks AFIO+GPIOA-E (0x1,4,8,0x10,0x20,0x40 via
  RCC_APB2PeriphClockCmd 0x9F78); AFIO_PCFR1 |= 0x04000000;
  GPIO_Init (0x9CC0) all 5 ports, pin mask 0xFFFF, mode 0x48 (IPU).
- GPIO_Init call sites total 8: 5x all-ports + PA5/PA7 AF_PP (SPI1, 0x50BE)
  + PA3-PA7 Out_PP / PB0 Out_PP (0x7226/0x7236).
- Direct: PB0 screen CS (BSHR/BCR 0x40010C10/14), PA6 screen DC,
  PA4 screen RST (GPIOA BSHR/BCR), PC1-PC3 ADC ch 11/12/13 hall keys
  (GPIOC CFGLR nibbles 0-3 analog), LED mux PC0/PC5/PC6 (mask 0x61,
  PP out via helper 0x43C6 nibble=3) + PB2/PB10/PB11 (mask 0xC04, OD
  nibble=7), encoder PB12/PB13/PB14 INDR read (0xEA20).
- Peripherals formed: TIM2/6/7, AFIO, GPIOA-E, ADC1 (+ADC2 HAL only),
  SPI1, DMA1/2, RCC, FLASH, CRC, USBHS 0x40023400, EXTEN 0x40023800,
  PWR/BKP. No ETH 0x40028000, no DVP 0x50050000, no DBGMCU 0xE0042000.
- ESIG: UID 0x1FFFF7E8 read for USB serial string (0x4550);
  0x1FFFF70C/720 in RCC/ADC HAL. No chip-ID/board-revision check.

## Current firmware diff
- Identical init: APB2 |= 0x7C, AFIO_PCFR1 |= 0x04000000, all ports
  0xFFFF input-pull (0x14D1A), same LED masks 0x61/0xC04, same encoder
  PB12-14, same SPI1 PA5/PA7 + PB0 CS. No pin-map change.
- Additions: SPI2 init (PB15 AF_OD, APB1 SPI2 clock, DMA1) at 0x10432,
  called from 0xBBB8; purpose unknown (shared/other-model code?).
- Same absence: ETH/DVP/DBGMCU. UID read at 0x14DF8.

## LQFP48 CH32V305CCT6 pin existence
All functional pins exist: PA3-PA7, PB0, PB2, PB6/PB7 (USBHS), PB10-PB15,
PC0-PC6 (datasheet Table 3-1). GPIO D/E: only PD0/PD1/PD2 bonded, no PE;
firmware clock-enables + configures GPIOD/E registers anyway (unbonded
port writes, harmless on this die family; current fw does same on v2).

## o3cpatch touchpoints (from o3cpatch.py + main.ld text)
MD5 trailer neuter (0x2DF84/0x2DFA0), reset vector 0x4000 -> custom init
-> orig 0x4F8C, menu_device_info 0x7BE0, USB cmd hook 0xA8EA, screen
layer hooks 0x66DC/0x6B80, menu_tick fb-clear skip 0x94F2, TIM6 ms
callback hook 0xEB3C, heap base word 0x2C430 (stock value 0x2001C000)
-> _end, custom code injected at flash 0x2C4D0 (zero padding after
stock size end 0x2C4C4), custom RAM 0x2001C000-0x2001F800.
No GPIO/peripheral code patched.

## External evidence
- "So you bricked your o3c v2.0 (CH32V305CCT6)" HackMD: v2.0 = 305CCT6,
  recovery only via WCH-LinkE SDI pads (CLK/DAT/GND/VCC/RST).
- CNX 2026-03 O3C specs: CH32V307WCU6. Nov 2026 back plate: 305CCT6.
  => 305 unit is the newer revision khang06 warns about.

## Verdict
Firmware audit finds NO GPIO/peripheral reason old fw or o3cpatch would
brick a 305CCT6: same pin map old vs current, no ETH/DVP, no chip-ID
gate, patches touch menu/USB/screen/heap only. Yet v2.0=305CCT6 brick
recovery guide exists, so brick mechanism is outside app GPIO usage:
likely bootloader difference (MD5/verify, load, option bytes) or a
component change (screen/sensor) making old fw hang/dead-menu with no
bootloader entry. Cannot distinguish offline. Treat Lio's unit as the
warned revision: do NOT downgrade/flash o3cpatch without SDI recovery
(WCH-LinkE) in hand.
