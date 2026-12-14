#ifndef ADDEND
#define ADDEND 0
#endif
.text
.globl answer
.type answer,@function
answer:
#ifdef MOVE
    cmpq $17, guard+8(%rip)
    jne .Lbad
#endif
#ifdef DIRECT
    cmpq $17, pointer(%rip)
    jne .Lbad
    mov $42, %eax
#else
    mov pointer(%rip), %rax
    mov (%rax), %eax
#endif
    ret
.Lbad:
    mov $1, %eax
    ret
    .space 64-(.-answer)
.size answer,.-answer
.data
.p2align 3
.globl guard
guard:
    .quad 17
#ifdef MOVE
    .quad 17,17
#endif
pointer:
#ifdef DIRECT
    .quad 17
#else
    .quad shared_data+ADDEND
#endif
#ifdef EXTRA
    .quad shared_data
#else
    .quad 17
#endif
.section .note.GNU-stack,"",@progbits
