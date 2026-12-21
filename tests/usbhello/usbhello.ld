ENTRY(_start)
MEMORY { RAM (rwx) : ORIGIN = 0x2001C000, LENGTH = 12K }
SECTIONS {
  .text : { KEEP(*(.text.entry)) *(.text*) *(.rodata*) } > RAM
  .data : { *(.data*) *(.sdata*) } > RAM
  .bss (NOLOAD) : {
    __bss_start = .;
    *(.bss*) *(.sbss*) *(COMMON)
    __bss_end = .;
  } > RAM
  __global_pointer$ = MIN(__DATA_BEGIN__ + 0x800, MAX(__DATA_END__ + 0x800, __DATA_BEGIN__ + 0x800));
  __DATA_BEGIN__ = ADDR(.data);
  __DATA_END__ = ADDR(.data) + SIZEOF(.data);
  /DISCARD/ : { *(.eh_frame*) *(.comment) *(.note*) }
}
