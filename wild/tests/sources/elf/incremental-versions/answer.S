#ifndef VARIANT
#define VARIANT 1
#endif
.section .text,"ax",@progbits
.globl answer_impl
.type answer_impl,@function
.symver answer_impl,answer@@LOCAL_VERSION
answer_impl:
#if VARIANT == 1
    .symver selected,choice@V1
#elif VARIANT == 2
    .symver selected,choice@V2
#elif VARIANT == 3
    .symver selected,choice@V3
#else
    .set selected,choice
#endif
    call selected@PLT
    ret
    .space 32-(.-answer_impl)
.size answer_impl,32
.section .note.GNU-stack,"",@progbits
