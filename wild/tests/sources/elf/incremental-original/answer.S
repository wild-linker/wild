.section .text,"ax",@progbits
.globl answer
.type answer,@function
answer:
#ifdef DIRECT
    mov value(%rip), %eax
#elif defined(GLOBAL_GOT)
    mov value@GOTPCREL(%rip), %rax
    mov (%rax), %eax
#elif defined(WEAK_REFERENCE)
    .weak missing
    mov $missing, %rax
    mov value(%rip), %eax
#else
    mov local_pointer@GOTPCREL(%rip), %rax
    mov (%rax), %rax
    mov (%rax), %eax
#endif
    ret
    .space 32-(.-answer)
.size answer,32
.section .data,"aw",@progbits
local_pointer:
    .quad value
.section .note.GNU-stack,"",@progbits
