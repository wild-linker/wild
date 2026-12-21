#ifndef EXTRA
#define EXTRA 0
#endif
.section .text,"ax",@progbits
.globl caller
.type caller,@function
caller:
#ifdef ADDED
#ifdef VERSIONED
.symver helper_ref,versioned_helper@V1
    call helper_ref
    mov %eax, %ebx
    call versioned_helper
    sub %ebx, %eax
    add %ebx, %eax
#else
    call helper
#endif
#ifdef USE_GOT
    mov added_data@GOTPCREL(%rip), %rcx
    add (%rcx), %eax
#else
    add added_data(%rip), %eax
#endif
    add $helper@SIZE, %eax
    add $EXTRA, %eax
#else
    mov $42, %eax
#endif
    ret
.size caller,.-caller
#ifdef DUPLICATE
.globl helper
helper:
    ret
#endif
.section .note.GNU-stack,"",@progbits
