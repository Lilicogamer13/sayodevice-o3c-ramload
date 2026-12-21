/* firmware-diff payload template. Generated payload = this template padded
 * to 256 bytes, then patch records at 0x2001C100:
 *   { u32 ram_addr; u32 len; u8 data[len] padded to 4 }* { u32 0 }
 * Replicates stable 1.4.12 startup, applies RAM patches after .data
 * copy + .bss clear, then stock CSR/SystemInit/mret to main.
 * RAM writes only. No flash writes. Replug = stock. */
    .section .text.entry, "ax"
    .globl _start
_start:
    li      gp, 0x20000DF8
    li      sp, 0x20013800
    li      a0, 0x2BC14
    li      a1, 0x20000000
    li      a2, 0x20000768
1:  lw      t0, 0(a0)
    sw      t0, 0(a1)
    addi    a0, a0, 4
    addi    a1, a1, 4
    bltu    a1, a2, 1b
    li      a0, 0x20000770
    li      a1, 0x2000EF0C
2:  sw      zero, 0(a0)
    addi    a0, a0, 4
    bltu    a0, a1, 2b
    /* patch records */
    li      s0, 0x2001C100
3:  lw      a1, 0(s0)          /* dst */
    beqz    a1, 6f
    lw      a2, 4(s0)          /* len */
    addi    a0, s0, 8          /* src */
    mv      t1, a2
4:  beqz    t1, 5f
    lbu     t0, 0(a0)
    sb      t0, 0(a1)
    addi    a0, a0, 1
    addi    a1, a1, 1
    addi    t1, t1, -1
    j       4b
5:  addi    a2, a2, 3
    andi    a2, a2, -4
    addi    s0, s0, 8
    add     s0, s0, a2
    j       3b
6:  fence   rw, rw
    li      t0, 0x1f
    csrw    0xbc0, t0
    li      t0, 0xb
    csrw    0x804, t0
    li      t0, 0x688
    csrs    mstatus, t0
    li      t0, 0x403b
    csrw    mtvec, t0
    li      t0, 0x10F72
    jalr    ra, t0, 0
    li      t0, 0xBA08
    csrw    mepc, t0
    mret
