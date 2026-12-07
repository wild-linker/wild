.section .text.second,"ax",@progbits
.globl second
.hidden second
.type second, @function
second:
    ret
.Lend:

// The same CIE as in the main file.
.section .eh_frame,"aw",@progbits
.Lcie:
    .long .Lcie_end - .Lcie - 4
    .long 0
    .byte 1
    .asciz "zPR"
    .uleb128 1
    .sleb128 -8
    .byte 16
    .uleb128 10
    .byte 0x00
    .quad pers
    .byte 0x1b
    .byte 0x0c, 7, 8, 0x90, 1
    .balign 8, 0
.Lcie_end:
.Lfde:
    .long .Lfde_end - .Lfde - 4
    .long . - .Lcie
    .long second - .
    .long .Lend - second
    .uleb128 0
    .balign 8, 0
.Lfde_end:

.section .note.GNU-stack,"",@progbits
