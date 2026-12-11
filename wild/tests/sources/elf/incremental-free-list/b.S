#ifndef SIZE
#define SIZE 8
#endif

.section pool,"a",@progbits
.p2align 3
.globl b
.type b,@object
b:
    .byte 20
    .space SIZE-1
.size b,SIZE

.section .text.b_check,"ax",@progbits
.globl b_check
.type b_check,@function
b_check:
#ifdef BSS_SIZE
    mov b_bss(%rip), %eax
#else
    xor %eax, %eax
#endif
    ret
    .space 16-(.-b_check)
.size b_check,16

#ifdef BSS_SIZE
.section .bss.b,"aw",@nobits
.p2align 3
b_bss:
    .space BSS_SIZE
#endif
.section .note.GNU-stack,"",@progbits
