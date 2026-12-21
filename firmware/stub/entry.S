/* O3C v2 stable 1.4.12 RAM-loader stub entry.
 * Linked at flash 0x2C400. Reached by `j stub` patched over the first
 * 4 bytes of the stock USB command handler at flash 0x84C4.
 * At entry: a0 = input report ptr, a1 = output report ptr, ra intact,
 * sp = stock stack, nothing of the stock prologue has run yet.
 * Displaced stock instructions (verified by capstone on stable .dec):
 *   0x84C4: c.addi16sp sp, -0x30   (bytes 79 71)
 *   0x84C6: c.swsp     s2, 0x20(sp) (bytes 4a d0)
 * Non-0xF0 commands replay them verbatim and resume at 0x84C8, so the
 * stock handler sees exactly the state it would have had. */
    .section .text.entry, "ax"
    .globl _stub_entry
    .globl _stub_trap
    .align 2
_stub_entry:
    lbu     t0, 1(a0)            /* input[1] = command byte */
    li      t1, 0xF0
    bne     t0, t1, .Lstock
    /* Our command: call C handler, preserve ra. a0/a1 already set.
     * C code follows the standard ABI, so callee-saved regs the stock
     * caller cares about are preserved by the handler itself. */
    addi    sp, sp, -16
    sw      ra, 12(sp)
    call    stub_handle          /* may not return on JUMP success */
    lw      ra, 12(sp)
    addi    sp, sp, 16
    ret                          /* jr ra, back to stock caller */
.Lstock:
    c.addi16sp sp, -0x30         /* displaced insn 1 */
    c.swsp  s2, 0x20(sp)         /* displaced insn 2 */
    li      t0, 0x84C8           /* absolute: `j 0x84C8` would be PC-relative */
    jr      t0                   /* resume stock handler prologue */

    .align 2
_stub_trap:                      /* mtvec target before payload jump */
    j       _stub_trap

    /* Conditional redraw gates (v8, Lio: screen off only while
     * injecting). Patched firmware jal-ra's here instead of the
     * stock draw-slice / fb-memcpy / flush calls. If stub state
     * is active (BEGIN seen, magic+st!=idle at 0x2001FF00) skip
     * the call (ret); otherwise tail-jump to the stock function
     * with args/ra untouched. ABORT subcommand / replug / reset
     * clears state and screen resumes. t0/t1 clobber only. */
    .globl _gate_slice
    .globl _gate_memcpy
    .globl _gate_flush
    .align 2
_gate_slice:
    li      t0, 0x2001FF00
    lw      t1, 0(t0)
    li      t0, 0x4F334C44
    bne     t1, t0, .Ldo_slice
    li      t0, 0x2001FF00
    lw      t1, 4(t0)
    bnez    t1, .Lskip
.Ldo_slice:
    li      t0, 0x124CC
    jr      t0
_gate_memcpy:
    li      t0, 0x2001FF00
    lw      t1, 0(t0)
    li      t0, 0x4F334C44
    bne     t1, t0, .Ldo_memcpy
    li      t0, 0x2001FF00
    lw      t1, 4(t0)
    bnez    t1, .Lskip
.Ldo_memcpy:
    li      t0, 0xFCE4
    jr      t0
_gate_flush:
    li      t0, 0x2001FF00
    lw      t1, 0(t0)
    li      t0, 0x4F334C44
    bne     t1, t0, .Ldo_flush
    li      t0, 0x2001FF00
    lw      t1, 4(t0)
    bnez    t1, .Lskip
.Ldo_flush:
    li      t0, 0x12E14
    jr      t0
.Lskip:
    ret
