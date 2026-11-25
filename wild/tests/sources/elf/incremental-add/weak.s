.weak weak_missing
.section .data,"aw",@progbits
#ifdef OMIT_REFERENCE
    .quad 0
#else
    .quad weak_missing
#endif
.section .note.GNU-stack,"",@progbits
