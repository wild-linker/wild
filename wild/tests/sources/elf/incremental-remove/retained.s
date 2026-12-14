.section .text,"ax",@progbits
.globl archived
archived:
    call helper
    ret
.section .note.GNU-stack,"",@progbits
