.section .text,"ax",@progbits
.globl choice_v1
.type choice_v1,@function
.symver choice_v1,choice@V1
choice_v1:
    mov $42, %eax
    ret
.size choice_v1,.-choice_v1

.globl choice_v2
.type choice_v2,@function
.symver choice_v2,choice@@V2
choice_v2:
    mov $43, %eax
    ret
.size choice_v2,.-choice_v2

.globl choice_v3
.type choice_v3,@function
.symver choice_v3,choice@V3
choice_v3:
    mov $44, %eax
    ret
.size choice_v3,.-choice_v3
.section .note.GNU-stack,"",@progbits
