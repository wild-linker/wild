#ifndef ALIAS
#define ALIAS versioned_helper
#endif
#ifndef PADDING
#define PADDING 0
#endif
#ifndef NOPS
#define NOPS 0
#endif
#ifndef VALUE
#define VALUE 30
#endif
#ifndef DATA
#define DATA 12
#endif
.section .text,"ax",@progbits
.globl anchor
anchor:
    ret
#ifdef ADDED
    .space PADDING
#ifdef WEAK
.weak helper
#else
.globl helper
#endif
#ifdef HIDDEN
.hidden helper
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
.symver helper,ALIAS@@V1
#elif defined(NONDEFAULT_VERSION)
.symver helper,ALIAS@V1
#endif
#endif
.section .data,"aw",@progbits
    .long 0
#ifdef ADDED
    .space PADDING
.globl added_data
#ifdef HIDDEN
.hidden added_data
#endif
.type added_data,@object
added_data:
    .long DATA
.size added_data,.-added_data
#endif
.section .note.GNU-stack,"",@progbits
