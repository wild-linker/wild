#ifndef PADDING
#define PADDING 0
#endif
#ifndef NOPS
#define NOPS 0
#endif
#ifndef VALUE
#define VALUE 24
#endif
#ifndef DATA
#define DATA 12
#endif
.section .text,"ax",@progbits
.globl anchor
anchor:
    ret
#ifndef REMOVE
    .space PADDING
#ifndef LOCAL
.globl helper
#endif
.type helper,@function
helper:
    .rept NOPS
    nop
    .endr
    mov $VALUE, %eax
    ret
.size helper,.-helper
#ifdef VERSIONED
.symver helper,versioned_helper@@V1
#ifndef DROP_EXTRA_VERSION
.symver helper,versioned_helper@V0
#endif
#endif
#endif
.section .data,"aw",@progbits
    .long 0
#ifndef REMOVE
    .space PADDING
#ifndef LOCAL
.globl datum
#endif
.type datum,@object
datum:
    .long DATA
.size datum,.-datum
#endif
.section .note.GNU-stack,"",@progbits
