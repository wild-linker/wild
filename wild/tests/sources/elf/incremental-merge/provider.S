#ifndef GROW
#define GROW 0
#endif
#ifndef VALUE
#define VALUE 35
#endif
#ifndef LETTER
#define LETTER 98
#endif

.text
.globl answer
.type answer,@function
answer:
    mov pointer(%rip), %rax
    cmpb $LETTER, (%rax)
    jne .Lbad
    cmpb $LETTER, .Lstring+1(%rip)
    jne .Lbad
    cmpl $VALUE, .Lconstant(%rip)
    jne .Lbad
    mov $VALUE, %edx
    mov $42, %eax
    ret
.Lbad:
    mov $100, %eax
    ret
.size answer,.-answer

.section .data,"aw",@progbits
pointer:
    .quad .Lstring+1

.section .rodata.str1.1,"aMS",@progbits,1
    .space GROW
.globl named_string
named_string:
.Lstring:
    .byte 97, LETTER, 99, 0

.section .rodata.cst4,"aM",@progbits,4
    .space GROW
.globl named_constant
named_constant:
.Lconstant:
    .long VALUE

.section .note.GNU-stack,"",@progbits
