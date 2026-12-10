.section .text,"ax",@progbits
retained:
    mov tls_value@GOTTPOFF(%rip), %rax
    mov shared_tls@GOTTPOFF(%rip), %rax
    data16 lea tls_value@TLSGD(%rip), %rdi
    .value 0x6666
    rex64
    call __tls_get_addr@PLT
#ifdef RETAIN_TLSLD
    lea tls_value@TLSLD(%rip), %rdi
    call __tls_get_addr@PLT
#endif
    mov %fs:tls_missing@TPOFF, %eax
    ret
.section .note.GNU-stack,"",@progbits
