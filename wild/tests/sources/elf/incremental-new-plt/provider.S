.text
.globl answer
.type answer,@function
answer:
#ifdef GOT
    mov imported_data@GOTPCREL(%rip), %rax
    mov (%rax), %eax
#elif defined(USE_PLT)
    call imported_func@PLT
#elif defined(GOT_CALL)
    call *imported_func@GOTPCREL(%rip)
#else
    mov $42, %eax
#endif
    ret
    .space 32-(.-answer)
.size answer,.-answer
.section .note.GNU-stack,"",@progbits
