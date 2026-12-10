#ifndef CALL
#define CALL 1
#endif
.globl helper
.type helper,@function
.globl datum
.type datum,@object
#ifdef WEAK
.weak helper
#endif
.section .text,"ax",@progbits
.globl caller
.type caller,@function
caller:
#if CALL
#ifdef VERSIONED
#ifndef DEFAULT_VERSION_ONLY
.symver helper_ref,versioned_helper@V1
    call helper_ref
#else
    call versioned_helper
#endif
#else
    call helper
#endif
#ifdef GOT
    mov datum@GOTPCREL(%rip), %rcx
    add (%rcx), %eax
#else
    add datum(%rip), %eax
#endif
    add $helper@SIZE, %eax
#else
    mov $42, %eax
#endif
    ret
.size caller,.-caller
#ifdef TRANSFER
helper:
    mov $24, %eax
    ret
.size helper,.-helper
.section .data,"aw",@progbits
datum:
    .long 12
.size datum,.-datum
#endif
.section .debug_info,"",@progbits
    .quad helper
.section .note.GNU-stack,"",@progbits
