.symver old_helper_ref,versioned_helper@V0
.section .data,"aw",@progbits
    .quad old_helper_ref
.section .note.GNU-stack,"",@progbits
