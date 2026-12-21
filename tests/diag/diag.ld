ENTRY(_start)
MEMORY { RAM (rwx) : ORIGIN = 0x2001C000, LENGTH = 12K }
SECTIONS { .text : { KEEP(*(.text.entry)) *(.text*) } > RAM
  /DISCARD/ : { *(.eh_frame*) *(.comment) *(.note*) } }
