#!/bin/sh
# Rebuild everything from source into built/.
# Needs: clang + ld.lld-23 + llvm-objcopy (riscv32), cargo, python3, openssl.
# Patched firmware image additionally needs decrypted stock image + o3cpatch
# key source for firmware/patch.py (see firmware/README-firmware.md);
# pass paths: STOCK_DEC=/path/stock.bin.dec ./build.sh
set -eu
cd "$(dirname "$0")"
mkdir -p built
firmware/stub/build.sh && cp firmware/stub/stub.bin built/
for t in hello hello2 usbhello diag; do
  tests/$t/build.sh
  cp tests/$t/*.bin built/
done
(cd tools && cargo build --release)
cp tools/target/release/sayo-ramload tools/target/release/sayo-flash built/
if [ -n "${STOCK_DEC:-}" ]; then
  python3 firmware/patch.py "$STOCK_DEC" firmware/stub/stub.bin built/patched_stable_1.4.12.bin
else
  echo "skip patched image: set STOCK_DEC=/path/to/app_O3C_stable_1.4.12.bin.dec"
fi
ls -l built/
