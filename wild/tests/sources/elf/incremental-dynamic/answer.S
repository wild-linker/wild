#ifndef VALUE
#define VALUE 40
#endif
.section .text,"ax",@progbits
.globl answer
.type answer,@function
answer:
#ifdef REFERENCE_DYNAMIC
    call shared_value@PLT
#elif defined(REFERENCE_TLS)
    mov %fs:tls_value@TPOFF, %eax
#else
    mov $VALUE, %eax
#endif
    ret
    .space 32-(.-answer)
.size answer,32
.section .note.GNU-stack,"",@progbits
