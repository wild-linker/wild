#ifndef VARIANT
#define VARIANT 0
#endif
#ifndef FAIL
#define FAIL 0
#endif

#if VARIANT == 1
// Change section indices and private symbol identities between generations.
.section .incremental_data,"aw",@progbits
local_pointer:
    .quad new_private_value
    .quad 0
new_private_value:
    .long 70
    .space 20
#endif

.section .incremental_code,"ax",@progbits
.Lcode_start:
#if FAIL == 1
    nop
#endif
.globl answer
.type answer,@function
answer:
#if FAIL == 3
    mov bonus@GOTPCREL(%rip), %rcx
#elif FAIL == 4
    mov missing(%rip), %eax
#elif FAIL == 7
    mov original_private_value+0x80000000(%rip), %eax
#elif VARIANT == 1
    mov local_pointer(%rip), %rcx
    mov (%rcx), %eax
    add $2, %eax
    sub private_zero(%rip), %eax
#else
    mov original_private_value(%rip), %eax
    add bonus(%rip), %eax
#endif
    ret
    .space 32-(.-answer)
.size answer,32
    .space 40-(.-.Lcode_start)

#if VARIANT != 1
.section .incremental_data,"aw",@progbits
original_private_value:
#if VARIANT == 2
    .long 20
#else
    .long 40
#endif
    .space 60
#endif
#if FAIL == 2
    .space 128
#endif
#if FAIL == 5
.globl added
added:
#endif
#if FAIL == 6
.section .debug_info,"",@progbits
    .byte 0
    .quad debug_only_undefined
#endif
.section .incremental_bss,"aw",@nobits
#if VARIANT == 1
    .space 8
#endif
private_zero:
    .space 8
#if VARIANT != 1
    .space 8
#endif
.section .note.GNU-stack,"",@progbits
