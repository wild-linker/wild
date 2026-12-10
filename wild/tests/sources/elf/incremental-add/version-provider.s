.section .text,"ax",@progbits
.globl old_helper
old_helper:
    ret
.symver old_helper,versioned_helper@V0
.section .note.GNU-stack,"",@progbits
