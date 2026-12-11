#ifndef NEIGHBOUR
#define NEIGHBOUR 2
#endif

.section .text.neighbour,"ax",@progbits
.p2align 4
    .fill 16,1,0xcc
.section .data.neighbour,"aw",@progbits
.p2align 3
.globl neighbour
.type neighbour,@object
neighbour:
    .long NEIGHBOUR
.size neighbour,4
.section .bss.neighbour,"aw",@nobits
.p2align 3
    .space 8
.section .rodata.neighbour,"a",@progbits
    .long 456
.section retained_data,"a",@progbits
    .byte 7
.section .note.GNU-stack,"",@progbits
