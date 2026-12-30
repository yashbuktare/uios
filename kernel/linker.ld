ENTRY(_start)
PHDRS { boot PT_LOAD; text PT_LOAD; ro PT_LOAD; rw PT_LOAD; note PT_NOTE; }
SECTIONS {
  . = 1M;
  .note.Xen : { KEEP(*(.note.Xen)) } :boot :note
  . = ALIGN(4K); __text_start = .;
  .text : { KEEP(*(.text.boot)) *(.text .text.*) } :text
  . = ALIGN(4K); __text_end = .;
  .rodata : { *(.rodata .rodata.*) } :ro
  . = ALIGN(4K); __rodata_end = .;
  .data : { *(.data .data.*) } :rw
  .bss : { *(.bss .bss.* COMMON) } :rw
  . = ALIGN(4K); __kernel_end = .;
  /DISCARD/ : { *(.eh_frame*) *(.note.gnu*) }
}
