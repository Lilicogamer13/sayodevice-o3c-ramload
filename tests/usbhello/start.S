    .section .text.entry, "ax"
    .globl _start
    .align 2
_start:
    li      sp, 0x20020000
    .option push
    .option norelax
    la      gp, __global_pointer$
    .option pop
    la      t0, _trap
    csrw    mtvec, t0
    la      t0, __bss_start
    la      t1, __bss_end
1:  bgeu    t0, t1, 2f
    sw      zero, 0(t0)
    addi    t0, t0, 4
    j       1b
2:  call    main
3:  j       3b
    .align 2
/* Trap = fast PA6 blink, so a fault is distinguishable from a
 * silent hang. GPIOA OUTDR=0x4001080C, PA6=bit6. Clock may be
 * off if fault pre-dates main; enable GPIOA clock here too. */
_trap:
    li      t0, 0x40021018
    lw      t1, 0(t0)
    ori     t1, t1, 0x5
    sw      t1, 0(t0)
    li      t0, 0x40010800
    lw      t1, 0(t0)
    li      t2, 0xF0FFFFFF
    and     t1, t1, t2
    li      t2, 0x03000000
    or      t1, t1, t2
    sw      t1, 0(t0)
    li      t0, 0x4001080C
4:  lw      t1, 0(t0)
    xori    t1, t1, 0x40
    sw      t1, 0(t0)
    li      t3, 2000000
5:  addi    t3, t3, -1
    bnez    t3, 5b
    j       4b
