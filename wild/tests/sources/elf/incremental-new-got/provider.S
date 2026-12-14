#ifndef VALUE
#define VALUE 42
#endif
#ifdef ADDED
#define TARGET added
#else
#define TARGET value
#endif
.text
.globl answer
.type answer,@function
answer:
#ifdef GOT
    mov TARGET@GOTPCREL(%rip), %rax
    mov (%rax), %eax
#else
    mov TARGET(%rip), %eax
#endif
    ret
    .space 32-(.-answer)
.size answer,.-answer
.data
#ifdef MOVE
    .skip 8
#endif
.globl value
.type value,@object
value:
    .long VALUE
.size value,.-value
#ifdef ADDED
.globl added
.type added,@object
added:
    .long VALUE
.size added,.-added
#endif
.section .note.GNU-stack,"",@progbits
