#ifndef EXTRA
#define EXTRA 0
#endif
#ifndef SHIFT
#define SHIFT 0
#endif
#ifndef ADJUSTMENT
#define ADJUSTMENT 0
#endif
.section .text.caller,"ax",@progbits
.globl caller
.type caller,@function
caller:
    call answer
    add $EXTRA, %eax
    ret
.size caller,.-caller
.section .data.adjustment,"aw",@progbits
.Ldata:
    .space SHIFT
.globl adjustment
.type adjustment,@object
adjustment:
    .long ADJUSTMENT
.size adjustment,4
    .space 16-(.-.Ldata)
.section .note.GNU-stack,"",@progbits
