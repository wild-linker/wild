.section .text,"ax",@progbits
.globl shared
shared:
    ret
.section .note.GNU-stack,"",@progbits
.weak imported
.section .data,"aw",@progbits
    .quad imported
