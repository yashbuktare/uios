# Every vector pushes (error, vector) plus all registers, giving one Frame layout.
.altmacro
.macro STUB n
stub_\n:
    .if !((\n == 8) || (\n >= 10 && \n <= 14) || (\n == 17) || (\n == 21))
    pushq $0
    .endif
    pushq $\n
    jmp trap_common
.endm
.macro ADDR n
    .quad stub_\n
.endm
.text
.set i, 0
.rept 48
    STUB %i
    .set i, i+1
.endr
STUB 128

trap_common:
    pushq %rax; pushq %rbx; pushq %rcx; pushq %rdx; pushq %rsi; pushq %rdi; pushq %rbp
    pushq %r8; pushq %r9; pushq %r10; pushq %r11; pushq %r12; pushq %r13; pushq %r14; pushq %r15
    cld
    pushfq; andq $~0x40000, (%rsp); popfq    # clear AC so SMAP stays on
    movq %rsp, %rdi
    movq %rsp, %rbp
    andq $-16, %rsp
    call trap_handler        # returns the Frame to resume (maybe another task)
    movq %rax, %rsp
    jmp trap_return

.global trap_return
trap_return:
    popq %r15; popq %r14; popq %r13; popq %r12; popq %r11; popq %r10; popq %r9; popq %r8
    popq %rbp; popq %rdi; popq %rsi; popq %rdx; popq %rcx; popq %rbx; popq %rax
    addq $16, %rsp
    iretq

.global enter_first
enter_first:                 # rdi = Frame
    movq %rdi, %rsp
    jmp trap_return

# Write probe with a known faulting instruction: returns 0, or 1 if it faulted.
.global probe_write, probe_insn, probe_fixup
probe_write:
    xorl %eax, %eax
probe_insn:
    movb $0, (%rdi)
    ret
probe_fixup:
    movl $1, %eax
    ret

.section .rodata
.align 8
.global stub_table
stub_table:
.set i, 0
.rept 48
    ADDR %i
    .set i, i+1
.endr
    .quad stub_128
