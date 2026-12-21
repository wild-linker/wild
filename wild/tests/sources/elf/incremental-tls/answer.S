#ifndef VARIANT
#define VARIANT 0
#endif
.section .text,"ax",@progbits
.globl answer
.type answer,@function
answer:
#if VARIANT == 1
    mov shared_tls@GOTTPOFF(%rip), %rax
    mov %fs:(%rax), %eax
#elif VARIANT == 2
    mov tls_value@GOTTPOFF(%rip), %rax
    mov %fs:(%rax), %eax
#elif VARIANT == 3
    sub $8, %rsp
    data16 lea tls_value@TLSGD(%rip), %rdi
    .value 0x6666
    rex64
    call __tls_get_addr@PLT
    add $8, %rsp
    mov (%rax), %eax
#elif VARIANT == 4
    sub $8, %rsp
    lea tls_value@TLSLD(%rip), %rdi
    call __tls_get_addr@PLT
    add $8, %rsp
    mov tls_value@DTPOFF(%rax), %eax
#elif VARIANT == 5
    mov tls_missing@GOTTPOFF(%rip), %rax
    mov %fs:(%rax), %eax
#else
    mov %fs:tls_value@TPOFF, %eax
#endif
    ret
    .space 64-(.-answer)
.size answer,64
.section .note.GNU-stack,"",@progbits
