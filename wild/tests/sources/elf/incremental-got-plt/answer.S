#ifndef VARIANT
#define VARIANT 1
#endif
#ifndef FAIL
#define FAIL 0
#endif
.section .text,"ax",@progbits
.globl answer
.type answer,@function
answer:
#if FAIL == 1
    mov missing_got@GOTPCREL(%rip), %rax
    mov (%rax), %eax
#elif FAIL == 2
    call *canonical_without_got@GOTPCREL(%rip)
#elif FAIL == 4
    mov local_pointer@GOTPCREL(%rip), %rax
    mov (%rax), %eax
#elif FAIL == 5
    .hidden shared_func
    call shared_func@PLT
#elif VARIANT == 1
    mov local_data@GOTPCREL(%rip), %rax
    mov (%rax), %eax
#elif VARIANT == 2
    mov shared_data@GOTPCREL(%rip), %rax
    mov (%rax), %eax
#elif VARIANT == 3
    call shared_func@PLT
#elif VARIANT == 4
    call *shared_func@GOTPCREL(%rip)
#elif VARIANT == 5
    mov canonical_func@GOTPCREL(%rip), %rax
    lea canonical_func(%rip), %rcx
    cmp %rcx, %rax
    jne .Lbad_address
    call *%rax
#elif VARIANT == 6
    call canonical_func@PLT
#elif VARIANT == 7
    mov high_address@GOTPCREL(%rip), %rax
    shr $32, %rax
    add $41, %eax
#else
    mov $42, %eax
#endif
    ret
#if VARIANT == 5
.Lbad_address:
    mov $1, %eax
    ret
#endif
    .space 32-(.-answer)
.size answer,32
.section .data,"aw",@progbits
local_pointer:
#if FAIL == 3
    .quad shared_data
#else
    .quad 0
#endif
.section .note.GNU-stack,"",@progbits
