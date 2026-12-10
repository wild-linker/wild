#ifndef VARIANT
#define VARIANT 0
#endif

.section .text.answer,"ax",@progbits
.p2align 4
.globl answer
.type answer,@function
answer:
    call private_function
    add private_data(%rip), %eax
    movzbl private_byte(%rip), %edx
    add %edx, %eax
    sub private_bss(%rip), %eax
    ret
    .space 32-(.-answer)
.size answer,32

#if VARIANT == 0
.section .text.old,"ax",@progbits
#else
.section .text.renamed,"ax",@progbits
#endif
.p2align 4
private_function:
#if VARIANT == 0
    mov $16, %eax
#elif VARIANT == 1
    mov $34, %eax
#else
    mov $49, %eax
#endif
    ret
#if VARIANT == 1
    .space 32-(.-private_function)
#elif VARIANT == 0
.section .text.removed,"ax",@progbits
.p2align 4
    .byte 0
#endif

#if VARIANT == 0
.section .data.old,"aw",@progbits,unique,1
.p2align 3
    .byte 123
.section .data.old,"aw",@progbits,unique,2
.p2align 3
private_data:
    .long 1
#else
.section .data.combined,"aw",@progbits
.p2align 3
private_data:
    .long 1
#if VARIANT == 1
    .space 12
#endif
#endif

#ifdef OVERFLOW
    .byte 1
#endif
#ifdef NEW_ALIGNMENT
.section .data.aligned,"aw",@progbits
.p2align 5
    .long 1
#endif
#ifdef NEW_SECTION
.section .new_output,"aw",@progbits
    .long 1
#endif

.section .data.byte,"aw",@progbits
private_byte:
    .byte 3

// Summing this output section checks that unused capacity is cleared, including
// when the replacement no longer contributes to this part at all.
#if VARIANT == 0
.section retained_data,"a",@progbits
    .byte 13
    .space 15
#elif VARIANT == 1
.section retained_data,"a",@progbits
    .byte 5
#endif

#if VARIANT == 0
.section .bss.old,"aw",@nobits
#else
.section .bss.renamed,"aw",@nobits
#endif
.p2align 3
private_bss:
    .space 4

#if VARIANT == 0
.section .rodata.removed,"a",@progbits
    .long 123
#endif
.section .note.GNU-stack,"",@progbits
