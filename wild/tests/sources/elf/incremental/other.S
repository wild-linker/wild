#ifndef ADJUSTMENT
#define ADJUSTMENT 0
#endif
.section .incremental_other,"aw",@progbits
.globl adjustment
.type adjustment,@object
adjustment:
    .long ADJUSTMENT
.size adjustment,4
#ifdef GROW
    .space 128
#endif
.section .note.GNU-stack,"",@progbits
