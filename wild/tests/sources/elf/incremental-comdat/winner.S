#ifndef VALUE
#define VALUE 20
#endif
#ifndef OMIT
.section .text.answer,"axG",@progbits,answer,comdat
#ifdef MOVE
.skip 16
#endif
.weak answer
.type answer,@function
answer:
    mov .Lvalue(%rip), %eax
    ret
.size answer,.-answer
.section .data.answer,"awG",@progbits,answer,comdat
.Lvalue:
    .long VALUE
#endif
#ifdef ADD
.section .text.extra,"axG",@progbits,extra,comdat
.weak extra
extra:
    ret
#endif
.section .note.GNU-stack,"",@progbits
