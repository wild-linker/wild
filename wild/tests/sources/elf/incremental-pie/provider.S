#ifndef VALUE
#define VALUE 42
#endif
.text
.globl answer
.type answer,@function
answer:
#ifdef DIRECT
    cmpq $17, local_pointer(%rip)
    jne .Lbad
    mov value(%rip), %eax
#elif defined(NEW_GOT)
#ifdef ADDED
    mov added_value@GOTPCREL(%rip), %rax
#else
    mov other_value@GOTPCREL(%rip), %rax
#endif
    mov (%rax), %eax
#else
    mov local_pointer(%rip), %rax
    mov (%rax), %eax
#endif
    ret
.Lbad:
    mov $1, %eax
    ret
    .space 32-(.-answer)
.size answer,.-answer
.data
.p2align 3
#ifdef MOVE
    .quad 17,17
#endif
.globl value
.hidden value
.type value,@object
value:
.Llocal:
    .long VALUE
.size value,.-value
.globl other_value
.hidden other_value
.type other_value,@object
other_value:
    .long VALUE
.size other_value,.-other_value
local_pointer:
#ifdef DIRECT
    .quad 17
#else
    .quad .Llocal
#endif
#ifdef EXTRA
    .quad .Llocal
#endif
#ifdef ADDED
.globl added_value
.hidden added_value
.type added_value,@object
added_value:
    .long VALUE
.size added_value,.-added_value
#endif
.section .note.GNU-stack,"",@progbits
