/* Hello payload startup. Linked at RAM 0x2001C000, entered by stub
 * JUMP with interrupts off, sp=0x20020000, mtvec=stub trap loop.
 * Sets up its own sp/gp/mtvec/.bss anyway; .data needs no copy
 * because the whole image (incl. initialized data) is already in RAM. */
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
_trap:
    j       _trap
