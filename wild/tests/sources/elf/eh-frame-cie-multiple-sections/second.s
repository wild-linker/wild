.section .text.second,"ax",@progbits
.globl second
.type second, @function
second:
    ret
.Lsecond_end:

// The same CIE as the shared one in the main file.
.section .eh_frame,"a",@progbits
.Lshared:
    .long .Lshared_end - .Lshared - 4
    .long 0
    .byte 1
    .asciz "zR"
    .uleb128 1
    .sleb128 -8
    .byte 16
    .uleb128 1
    .byte 0x1b
    .byte 0x0c, 7, 8, 0x90, 1
    .balign 8, 0
.Lshared_end:
.Lsecond_fde:
    .long .Lsecond_fde_end - .Lsecond_fde - 4
    .long . - .Lshared
    .long second - .
    .long .Lsecond_end - second
    .uleb128 0
    .balign 8, 0
.Lsecond_fde_end:

.section .note.GNU-stack,"",@progbits
