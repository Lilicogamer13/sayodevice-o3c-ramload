    .section .text.entry, "ax"
    .globl _start
    .align 2
_start:
    /* immediate jump back to stock app reset vector (flash 0x4000).
       If payload executes at all, stock startup reruns and device
       should re-enumerate as 8089:0009 LioOwnsThis. */
    li t0, 0x4000
    jr t0
