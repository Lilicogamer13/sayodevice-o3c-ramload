
ENTRY(_start)
MEMORY { RAM (rwx) : ORIGIN = 0x20016000, LENGTH = 38912 }
SECTIONS {
  .text : { KEEP(*(.text.start)) *(.text*) *(.rodata*) } > RAM
  .data : { *(.sdata*) *(.data*) } > RAM
  .bss (NOLOAD) : { *(.sbss*) *(.bss*) *(COMMON) } > RAM
  _bss_start = ADDR(.bss);
  _bss_end = ADDR(.bss) + SIZEOF(.bss);
  _stack_top = ORIGIN(RAM) + LENGTH(RAM);
  /DISCARD/ : { *(.eh_frame*) *(.note*) *(.comment) }
}
