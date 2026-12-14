#ifndef VALUE
#define VALUE 42
#endif
.section .data,"aw",@progbits
.globl value
.type value,@object
value:
    .long VALUE
.size value,4
.section .note.GNU-stack,"",@progbits
