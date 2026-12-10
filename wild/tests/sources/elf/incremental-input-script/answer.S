#ifndef VALUE
#define VALUE -42
#endif
.text
.globl answer
.type answer,@function
answer:
    mov $VALUE, %eax
    ret
.size answer,.-answer
.section .note.GNU-stack,"",@progbits
