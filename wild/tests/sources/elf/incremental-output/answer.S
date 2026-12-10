#ifndef ANSWER
#define ANSWER 40
#endif
.section .text,"ax",@progbits
.globl answer
.type answer,@function
answer:
    mov $ANSWER, %eax
    ret
.size answer,.-answer
.section .note.GNU-stack,"",@progbits
