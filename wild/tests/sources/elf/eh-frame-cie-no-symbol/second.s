.section .text.second,"ax",@progbits
.globl second
.type second, @function
second:
    ret
.Lsecond_end:

// The same CIE as in the main file, without the relocation that does nothing.
.section .eh_frame,"a",@progbits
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
.Lcie_personality:
    .quad 0
    .byte 0x1b
    .byte 0x0c, 7, 8, 0x90, 1
    .balign 8, 0
.Lcie_end:
    .reloc .Lcie_personality, R_X86_64_64, 0x1234
.Lsecond_fde:
    .long .Lsecond_fde_end - .Lsecond_fde - 4
    .long . - .Lcie
    .long second - .
    .long .Lsecond_end - second
    .uleb128 0
    .balign 8, 0
.Lsecond_fde_end:

.section .note.GNU-stack,"",@progbits
