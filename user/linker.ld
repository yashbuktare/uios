ENTRY(_start)
SECTIONS {
  . = 0x40000000;
  .header : { QUAD(__text_end) QUAD(__ro_end) QUAD(__mem_end) QUAD(_start) }
  .text : { KEEP(*(.text.start)) *(.text .text.*) }
  . = ALIGN(4K); __text_end = .;
  .rodata : { *(.rodata .rodata.*) }
  . = ALIGN(4K); __ro_end = .;
  .data : { *(.data .data.*) }
  .bss : { *(.bss .bss.* COMMON) }
  . = ALIGN(4K); __mem_end = .;
  /DISCARD/ : { *(.eh_frame*) *(.note*) }
}
