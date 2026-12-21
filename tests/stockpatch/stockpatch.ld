ENTRY(_start)
MEMORY { RAM (rwx) : ORIGIN = 0x2001C000, LENGTH = 12K }
SECTIONS {
  .text : { *(.text.entry) *(.text*) } > RAM
  /DISCARD/ : { *(.comment) *(.note*) *(.eh_frame*) }
}
