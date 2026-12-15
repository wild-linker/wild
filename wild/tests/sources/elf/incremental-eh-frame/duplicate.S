#ifndef EXTRA
#define EXTRA 0
#endif

.text
.space EXTRA * 4, 0x90
.Lfunction:
    ret

.section .eh_frame,"a",@progbits
.p2align 3
.Lcie:
.long .Lcie_end - .Lcie_start
.Lcie_start:
.long 0
.byte 1
.asciz "zR"
.uleb128 1
.sleb128 -8
.byte 16
.uleb128 1
.byte 0x1b
.byte 0x0c, 7, 8
.byte 0x90, 1
.p2align 3
.Lcie_end:

.rept 2
.long 2f - 1f
1:
.long . - .Lcie
.long .Lfunction - .
.long 1
.uleb128 0
.p2align 3
2:
.endr
.section .note.GNU-stack,"",@progbits
