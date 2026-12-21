    .section .text.entry, "ax"
    .globl _start
    .align 2
_start:
    /* enable AFIO+GPIOA clocks: RCC APB2PCENR 0x40021018 |= 0x5 */
    li t0, 0x40021018
    lw t1, 0(t0)
    ori t1, t1, 0x5
    sw t1, 0(t0)
    /* PA6 push-pull output 50MHz: GPIOA CRL 0x40010800, nibble6=0x3 */
    li t0, 0x40010800
    lw t1, 0(t0)
    li t2, 0xF0FFFFFF
    and t1, t1, t2
    li t2, 0x03000000
    or t1, t1, t2
    sw t1, 0(t0)
    li t0, 0x4001080C   /* GPIOA OUTDR */
1:  lw t1, 0(t0)
    xori t1, t1, 0x40   /* PA6 */
    sw t1, 0(t0)
    li t3, 4000000      /* ~slow visible blink */
2:  addi t3, t3, -1
    bnez t3, 2b
    j 1b
