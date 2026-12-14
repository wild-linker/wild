.text
    call seed_func@PLT
#ifdef WITH_GOT
    mov imported_func@GOTPCREL(%rip), %rax
#endif
.data
.p2align 3
    .quad imported_func,imported_data
.section .note.GNU-stack,"",@progbits
