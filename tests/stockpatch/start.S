/* stockpatch: temp RAM patch reusing stock firmware USB stack.
 * Replicates stable 1.4.12 startup (flash 0x14AB8) exactly:
 * gp=0x20000DF8 sp=0x20013800, .data LMA 0x2BC14 -> 0x20000000..0x20000768,
 * .bss 0x20000770..0x2000EF0C zero, csrw 0xbc0=0x1f, 0x804=0xb,
 * mstatus|=0x688, mtvec=0x403b, call SystemInit 0x10F72, mret to main 0xBA08.
 * Only difference: after .data copy, patch RAM device descriptor
 * (served by stock GET_DESCRIPTOR from 0x20000000, ISR 0x107C6):
 * PID 0x0009 -> 0x9999 at +10, bcdDevice 0x090C -> 0x0999 at +12.
 * No flash writes. Replug = stock. */
    .section .text.entry, "ax"
    .globl _start
_start:
    li      gp, 0x20000DF8
    li      sp, 0x20013800
    /* .data copy */
    li      a0, 0x2BC14
    li      a1, 0x20000000
    li      a2, 0x20000768
1:  lw      t0, 0(a0)
    sw      t0, 0(a1)
    addi    a0, a0, 4
    addi    a1, a1, 4
    bltu    a1, a2, 1b
    /* .bss clear */
    li      a0, 0x20000770
    li      a1, 0x2000EF0C
2:  sw      zero, 0(a0)
    addi    a0, a0, 4
    bltu    a0, a1, 2b
    /* temp patch RAM device descriptor */
    li      a0, 0x20000000
    li      t0, 0x9999
    sh      t0, 10(a0)          /* idProduct */
    li      t0, 0x0999
    sh      t0, 12(a0)          /* bcdDevice */
    fence   rw, rw
    /* startup CSRs, same as stock */
    li      t0, 0x1f
    csrw    0xbc0, t0
    li      t0, 0xb
    csrw    0x804, t0
    li      t0, 0x688
    csrs    mstatus, t0
    li      t0, 0x403b
    csrw    mtvec, t0
    /* SystemInit */
    li      t0, 0x10F72
    jalr    ra, t0, 0
    /* mret to main, same as stock startup */
    li      t0, 0xBA08
    csrw    mepc, t0
    mret
