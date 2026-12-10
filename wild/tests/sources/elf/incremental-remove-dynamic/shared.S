.section .text,"ax",@progbits
.globl shared
shared:
    ret
.section .note.GNU-stack,"",@progbits
#ifdef REFERENCE
.section .data,"aw",@progbits
    .quad helper
#endif
