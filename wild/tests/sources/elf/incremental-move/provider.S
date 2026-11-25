#ifndef PADDING
#define PADDING 0
#endif
#ifndef NOPS
#define NOPS 0
#endif
.section .text.provider,"ax",@progbits
.Lstart:
    .space PADDING
.globl answer
.type answer,@function
answer:
    .rept NOPS
    nop
    .endr
#ifdef BAD_RELOCATION
    mov adjustment+0x80000000(%rip), %eax
#else
    mov adjustment(%rip), %eax
#endif
    add $16, %eax
    ret
.size answer,.-answer
    .space 96-(.-.Lstart)
.section .note.GNU-stack,"",@progbits
