#!/usr/bin/env python3
"""Patch stable 1.4.12 decrypted image with RAM-loader stub, re-encrypt.
Offline only: reads/writes local files, never touches a device, never
runs o3cpatch code (the public AES key is parsed as text via ast).
Usage: patch.py [stock.dec] [stub.bin] [out_encrypted.bin]
Defaults are the paths in this workspace. Verification is built in and
the script exits nonzero if any check fails."""
import ast, hashlib, struct, subprocess, sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
STOCK_DEC = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "app_O3C_stable_1.4.12.bin.dec"
STOCK_ENC = ROOT / "app_O3C_stable_1.4.12.bin"
STUB = Path(sys.argv[2]) if len(sys.argv) > 2 else HERE / "stub" / "stub.bin"
OUT_ENC = Path(sys.argv[3]) if len(sys.argv) > 3 else HERE / "patched_stable_1.4.12.bin"
OUT_DEC = HERE / "patched_stable_1.4.12.bin.dec"
KEY_SRC = ROOT / "o3cpatch" / "src" / "py" / "o3cpatch.py"

LOAD = 0x4000
HOOK_FLASH, STUB_FLASH = 0x84C4, 0x2C400
HOOK_OFF, STUB_OFF = HOOK_FLASH - LOAD, STUB_FLASH - LOAD
TRAILER_OFF, MD5_OFF = 0x29F80, 0x29FA0
EXPECTED_HOOK = bytes.fromhex("79714ad0")  # c.addi16sp sp,-0x30; c.swsp s2,0x20(sp)
# v8: conditional redraw gate. Runtime gate flag (flags bit1)
# did not stop clobber on device (v7, VERIFY flat 25-26/26,
# state lost every ~1800 B) despite correct gp/flags address
# and no periodic re-setter. Sole callers: draw slice 0x124CC
# @0xBD38, fb memcpy @0xBD58, flush 0x12E14 @0xBD5C. Each call
# is redirected (jal ra) to a stub trampoline that skips the
# call only while stub state is active (BEGIN..JUMP/ABORT/
# replug); screen normal otherwise (Lio requirement).
GATE_CALLS = {0xBD38: ("ef604079", "_gate_slice"),
              0xBD58: ("ef30d078", "_gate_memcpy"),
              0xBD5C: ("ef70800b", "_gate_flush")}

def fail(msg):
    print(f"FAIL: {msg}"); sys.exit(1)

def load_key() -> bytes:
    """Parse KEY = b'...' assignment as text; do not import/run the file."""
    tree = ast.parse(KEY_SRC.read_text())
    for node in ast.walk(tree):
        if isinstance(node, ast.Assign) and any(
                isinstance(t, ast.Name) and t.id == "KEY" for t in node.targets):
            key = ast.literal_eval(node.value)
            if isinstance(key, (bytes, bytearray)) and len(key) == 32:
                return bytes(key)
    fail("32-byte KEY literal not found in o3cpatch.py text")

def aes(data: bytes, key: bytes, decrypt: bool) -> bytes:
    assert len(data) % 16 == 0
    cmd = ["openssl", "enc", "-aes-256-cbc", "-K", key.hex(),
           "-iv", "00" * 16, "-nopad"] + (["-d"] if decrypt else [])
    r = subprocess.run(cmd, input=data, capture_output=True)
    if r.returncode != 0:
        fail(f"openssl failed: {r.stderr.decode(errors='replace')[:200]}")
    return r.stdout

def jal_x0(pc: int, target: int) -> bytes:
    off = target - pc
    assert off % 2 == 0 and -(1 << 20) <= off < (1 << 20), hex(off)
    imm = off & 0x1FFFFF
    insn = (((imm >> 20) & 1) << 31 | ((imm >> 1) & 0x3FF) << 21 |
            ((imm >> 11) & 1) << 20 | ((imm >> 12) & 0xFF) << 12 | 0x6F)
    return struct.pack("<I", insn)

def jal_target(pc: int, word: bytes) -> int:
    insn = struct.unpack("<I", word)[0]
    assert insn & 0x7F == 0x6F and (insn >> 7) & 0x1F == 0, "not jal x0"
    imm = (((insn >> 31) & 1) << 20 | ((insn >> 12) & 0xFF) << 12 |
           ((insn >> 20) & 1) << 11 | ((insn >> 21) & 0x3FF) << 1)
    if imm & (1 << 20):
        imm -= 1 << 21
    return pc + imm

def disasm(data: bytes, addr: int, count: int) -> str:
    try:
        from capstone import Cs, CS_ARCH_RISCV, CS_MODE_RISCV32, CS_MODE_RISCVC
    except ImportError:
        return "(capstone with RISC-V unavailable in this python)"
    md = Cs(CS_ARCH_RISCV, CS_MODE_RISCV32 | CS_MODE_RISCVC)
    out = []
    for i in md.disasm(data, addr):
        out.append(f"  {i.address:#x}: {i.mnemonic} {i.op_str}".rstrip())
        if len(out) >= count:
            break
    return "\n".join(out)

def main():
    stock = STOCK_DEC.read_bytes()
    stub = STUB.read_bytes()
    key = load_key()
    print(f"stock decrypted: {len(stock)} B, stub: {len(stub)} B")

    # --- reproduce stock checks before patching anything ---
    if len(stock) != 172032:
        fail("unexpected stock size")
    load_addr, size = struct.unpack_from("<II", stock, TRAILER_OFF)
    print(f"trailer: load={load_addr:#x} size={size:#x}")
    if load_addr != LOAD:
        fail("trailer load addr mismatch")
    # MD5 formula (plan, reproduced): md5(decrypted[:size]) where size is
    # the trailer field used directly as a file-slice length (0x2837C),
    # NOT size-LOAD. Stored digest sits at file MD5_OFF.
    stock_md5 = hashlib.md5(stock[:size]).digest()
    if stock_md5 != stock[MD5_OFF:MD5_OFF + 16]:
        fail("stock MD5 check NOT reproduced")
    print(f"stock MD5 reproduced: md5(dec[:{size:#x}]) == trailer digest")
    if STOCK_ENC.exists():
        if aes(STOCK_ENC.read_bytes(), key, decrypt=True) != stock:
            fail("stock encrypted file does not decrypt to stock .dec")
        print("stock AES decrypt == .dec (key/IV/mode confirmed)")
    if stock[HOOK_OFF:HOOK_OFF + 4] != EXPECTED_HOOK:
        fail(f"hook site bytes {stock[HOOK_OFF:HOOK_OFF+4].hex()} != expected displaced insns")
    print("hook site bytes match displaced insns (c.addi16sp/c.swsp)")
    if any(stock[STUB_OFF:STUB_OFF + len(stub)]):
        fail("stub region in stock is not zero padding")
    if STUB_OFF + len(stub) > TRAILER_OFF:
        fail("stub overruns trailer")
    print(f"stub region file {STUB_OFF:#x}..{STUB_OFF+len(stub):#x} is zero padding, "
          f"{TRAILER_OFF-(STUB_OFF+len(stub))} B spare before trailer")

    # --- patch ---
    for flash, (expect, _sym) in GATE_CALLS.items():
        if stock[flash - LOAD:flash - LOAD + 4].hex() != expect:
            fail(f"redraw call site {flash:#x} bytes mismatch")
    # Gate trampoline addresses from stub.elf symbols.
    nm = subprocess.run(["llvm-nm-23", str(STUB.with_name("stub.elf"))],
                        capture_output=True, text=True)
    syms = {}
    for line in nm.stdout.splitlines():
        parts = line.split()
        if len(parts) == 3:
            syms[parts[2]] = int(parts[0], 16)
    img = bytearray(stock)
    for flash, (_expect, sym) in GATE_CALLS.items():
        if sym not in syms:
            fail(f"gate symbol {sym} not in stub.elf")
        # jal ra, gate (original was jal ra, stock_fn)
        off = syms[sym] - flash
        imm = off & 0x1FFFFF
        insn = (((imm >> 20) & 1) << 31 | ((imm >> 1) & 0x3FF) << 21 |
                ((imm >> 11) & 1) << 20 | ((imm >> 12) & 0xFF) << 12 |
                (1 << 7) | 0x6F)
        img[flash - LOAD:flash - LOAD + 4] = struct.pack("<I", insn)
        print(f"redraw gate {flash:#x} -> {sym} {syms[sym]:#x}")
    img[HOOK_OFF:HOOK_OFF + 4] = jal_x0(HOOK_FLASH, STUB_FLASH)
    img[STUB_OFF:STUB_OFF + len(stub)] = stub
    # Stub is past `size`, i.e. outside the MD5 range; only the 4 hook
    # bytes change the digest. Recompute anyway, per formula.
    img[MD5_OFF:MD5_OFF + 16] = hashlib.md5(bytes(img[:size])).digest()
    patched = bytes(img)

    # --- verify patched ---
    if hashlib.md5(patched[:size]).digest() != patched[MD5_OFF:MD5_OFF + 16]:
        fail("patched MD5 invalid")
    print("patched MD5 valid per md5(dec[:size]) formula")
    diff = [i for i in range(len(stock)) if stock[i] != patched[i]]
    allowed = (set(range(HOOK_OFF, HOOK_OFF + 4)) |
               set().union(*[set(range(f - LOAD, f - LOAD + 4)) for f in GATE_CALLS]) |
               set(range(STUB_OFF, STUB_OFF + len(stub))) |
               set(range(MD5_OFF, MD5_OFF + 16)))
    if not set(diff) <= allowed:
        fail(f"diff outside allowed regions: {[hex(i) for i in diff if i not in allowed][:10]}")
    regions = {
        "hook": sum(1 for i in diff if HOOK_OFF <= i < HOOK_OFF + 4),
        "nop": sum(1 for i in diff if any(f - LOAD <= i < f - LOAD + 4 for f in GATE_CALLS)),
        "stub": sum(1 for i in diff if STUB_OFF <= i < STUB_OFF + len(stub)),
        "md5": sum(1 for i in diff if MD5_OFF <= i < MD5_OFF + 16),
    }
    print(f"diff vs stock: {len(diff)} B changed, all inside hook/stub/MD5 "
          f"(hook {regions['hook']}/4, redraw-gate {regions['nop']}/12, stub {regions['stub']}/{len(stub)}, md5 {regions['md5']}/16)")
    tgt = jal_target(HOOK_FLASH, patched[HOOK_OFF:HOOK_OFF + 4])
    if tgt != STUB_FLASH:
        fail(f"hook jal target {tgt:#x} != {STUB_FLASH:#x}")
    print(f"hook jal x0 target = {tgt:#x} (stub base)")

    enc = aes(patched, key, decrypt=False)
    if aes(enc, key, decrypt=True) != patched:
        fail("AES roundtrip mismatch")
    print("AES-256-CBC zero-IV roundtrip: decrypt(encrypt(patched)) == patched")
    OUT_DEC.write_bytes(patched)
    OUT_ENC.write_bytes(enc)
    print(f"wrote {OUT_DEC} ({len(patched)} B)")
    print(f"wrote {OUT_ENC} ({len(enc)} B) md5={hashlib.md5(enc).hexdigest()}")
    print("hook site disasm (patched):")
    print(disasm(patched[HOOK_OFF:HOOK_OFF + 16], HOOK_FLASH, 4))
    print("stub entry disasm:")
    print(disasm(patched[STUB_OFF:STUB_OFF + 48], STUB_FLASH, 14))
    print("ALL CHECKS PASSED")

if __name__ == "__main__":
    main()
