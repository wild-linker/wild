#ifndef CALL
#define CALL 1
#endif
.section .text,"ax",@progbits
.globl second_caller
second_caller:
#if CALL
    call helper
#endif
    ret
.section .note.GNU-stack,"",@progbits
