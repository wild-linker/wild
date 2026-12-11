#ifndef VALUE
#define VALUE 2
#endif
.section .data,"aw",@progbits
.globl value
.type value,@object
value:
    .long VALUE
.size value,4
#ifdef GROW
    .long 0
#endif
.section .note.GNU-stack,"",@progbits
