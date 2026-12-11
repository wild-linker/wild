.section .text.guard,"ax",@progbits
.p2align 4
.globl guard
.type guard,@function
guard:
    xor %eax, %eax
    ret
    .space 16-(.-guard)
.size guard,16

.section .data.guard,"aw",@progbits
.p2align 4
.globl guard_data
guard_data:
    .byte 7
    .space 15

.section .rodata.guard,"a",@progbits
.p2align 4
.globl guard_constant
guard_constant:
    .byte 9
    .space 15

.section .bss.guard,"aw",@nobits
.p2align 4
.globl guard_bss
guard_bss:
    .space 16
.section .note.GNU-stack,"",@progbits
