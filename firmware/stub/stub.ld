ENTRY(_stub_entry)
MEMORY { FLASH (rx) : ORIGIN = 0x2C400, LENGTH = 0x1B80 } /* to trailer 0x2DF80 */
SECTIONS {
  .text : {
    KEEP(*(.text.entry))
    *(.text*)
    *(.rodata*)
  } > FLASH
  /DISCARD/ : { *(.eh_frame*) *(.comment) *(.note*) }
}
