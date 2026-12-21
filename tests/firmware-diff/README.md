# firmware-diff (--firmware mode)

`sayo-ramload --firmware modified.bin` diffs a modified-stock stable
1.4.12 image (encrypted CDN or decrypted, auto-detected via trailer
MD5) against stock, generates a RAM temp-patch payload, and boots it
through the stub. NEVER flashes; replug recovers stock.

Classification:
- .data diffs (file 0x27C14..0x2837C -> RAM 0x20000000): RAM writes
  applied after startup .data copy, before stock main.
- vector table diffs (file <0x100): HOOKABLE (mtvec RAM table could
  redirect), reported, not applied.
- other flash code diffs: UNSUPPORTED, reported with flash address.
- trailer diffs: metadata, ignored.
Boot refused if hookable/unsupported diffs exist, unless
--allow-partial (RAM diffs only, loudly warned).
Payload = 256B template (template.S) + patch records; 12KB cap.

Commands:
  sudo ./built/sayo-ramload --firmware modified.bin --dry-run
  sudo ./built/sayo-ramload --firmware modified.bin
Stock auto-found at built/app_O3C_stable_1.4.12.bin or --stock.
