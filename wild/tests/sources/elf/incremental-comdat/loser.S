#ifndef ADJUST
#define ADJUST 2
#endif
#include "winner.S"
.text
.globl other
.type other,@function
other:
    call answer
    add $ADJUST, %eax
    ret
.size other,.-other
.section .note.GNU-stack,"",@progbits
