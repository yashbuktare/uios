# PVH entry: 32-bit protected mode, paging off, %ebx = start info.
.section .note.Xen, "a", @note
.align 4
.long 4, 4, 18
.asciz "Xen"
.long _start

.section .text.boot, "ax"
.code32
.global _start
_start:
    cli
    cld
    movl %ebx, %esi
    movl $__boot_stack_top, %esp
    # Temporary 1 GiB identity map with 2 MiB pages.
    movl $boot_pdpt + 3, boot_pml4
    movl $boot_pd + 3, boot_pdpt
    xorl %ecx, %ecx
1:  movl %ecx, %eax
    shll $21, %eax
    orl $0x83, %eax
    movl %eax, boot_pd(,%ecx,8)
    incl %ecx
    cmpl $512, %ecx
    jne 1b
    movl $boot_pml4, %eax
    movl %eax, %cr3
    movl %cr4, %eax
    orl $0x20, %eax          # PAE
    movl %eax, %cr4
    movl $0xC0000080, %ecx   # EFER
    rdmsr
    orl $0x900, %eax         # LME | NXE
    wrmsr
    movl %cr0, %eax
    orl $0x80010004, %eax    # PG | WP | EM (no x87/SIMD until state is saved)
    movl %eax, %cr0
    lgdt boot_gdtr
    ljmpl $0x08, $long_mode
.code64
long_mode:
    movw $0x10, %ax
    movw %ax, %ds
    movw %ax, %es
    movw %ax, %ss
    movq $__boot_stack_top, %rsp
    movl %esi, %edi
    call kmain
    ud2

.section .rodata
.align 8
boot_gdt:
    .quad 0, 0x00AF9A000000FFFF, 0x00CF92000000FFFF
boot_gdtr:
    .word 23
    .long boot_gdt

.section .bss
.align 4096
boot_pml4: .skip 4096
boot_pdpt: .skip 4096
boot_pd:   .skip 4096
.skip 32768
__boot_stack_top:
