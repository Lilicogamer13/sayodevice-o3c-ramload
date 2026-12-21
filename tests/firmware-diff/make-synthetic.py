#!/usr/bin/env python3
"""Make synthetic modified-stock image from stock decrypted image."""
import hashlib, sys
d = bytearray(open(sys.argv[1], 'rb').read())
DATA = 0x27C14
d[DATA+12] = 0x99; d[DATA+13] = 0x09   # bcdDevice 9.99
d[DATA+0x100] ^= 0xFF                  # .data config byte
size = int.from_bytes(d[0x29F84:0x29F88], 'little')
d[0x29FA0:0x29FB0] = hashlib.md5(bytes(d[:size])).digest()
open(sys.argv[2], 'wb').write(d)
