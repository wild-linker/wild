// Checks that we merge identical CIEs in an object that has more than one .eh_frame section, both
// across its sections and with other objects. The assembler puts all CFI directives in one
// .eh_frame section, so the CIEs and FDEs are written by hand here.
//#AbstractConfig:base
//#Arch:x86_64
//#Object:second.s

//#Config:gc:base
//#LinkArgs:-no-pie --eh-frame-hdr --gc-sections
//#ReferenceLinkers:bfd

//#Config:gc-size:gc
// `dead` is gone, and with it the first copy of the shared CIE, so we write the copy in the second
// section. `second.s` uses it too. Two CIEs and three FDEs of 24 bytes each, and the terminator.
//#ReferenceLinkers:
//#ExpectSection:.eh_frame size=124

//#Config:no-gc:base
//#LinkArgs:-no-pie --eh-frame-hdr --no-gc-sections
//#ReferenceLinkers:bfd

//#Config:no-gc-size:no-gc
// We write the first copy of the shared CIE, in the first section. Two CIEs and four FDEs of 24
// bytes each, and the terminator.
//#ReferenceLinkers:
//#ExpectSection:.eh_frame size=148

.section .text.live,"ax",@progbits
live:
    ret
.Llive_end:

.section .text.dead,"ax",@progbits
dead:
    ret
.Ldead_end:

.section .text._start,"ax",@progbits
.globl _start
_start:
    call live
    call second
    mov $60, %eax
    mov $42, %edi
    syscall
.L_start_end:

// The first section: a CIE that no other object has, then the first copy of the shared CIE.
.section .eh_frame,"a",@progbits,unique,1
.Lother:
    .long .Lother_end - .Lother - 4
    .long 0
    .byte 1
    .asciz "zR"
    .uleb128 1
    .sleb128 -4
    .byte 16
    .uleb128 1
    .byte 0x1b
    .byte 0x0c, 7, 8, 0x90, 1
    .balign 8, 0
.Lother_end:
.Llive_fde:
    .long .Llive_fde_end - .Llive_fde - 4
    .long . - .Lother
    .long live - .
    .long .Llive_end - live
    .uleb128 0
    .balign 8, 0
.Llive_fde_end:
.Lshared1:
    .long .Lshared1_end - .Lshared1 - 4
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
.Lshared1_end:
.Ldead_fde:
    .long .Ldead_fde_end - .Ldead_fde - 4
    .long . - .Lshared1
    .long dead - .
    .long .Ldead_end - dead
    .uleb128 0
    .balign 8, 0
.Ldead_fde_end:

// The second section: another copy of the shared CIE.
.section .eh_frame,"a",@progbits,unique,2
.Lshared2:
    .long .Lshared2_end - .Lshared2 - 4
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
.Lshared2_end:
.Lstart_fde:
    .long .Lstart_fde_end - .Lstart_fde - 4
    .long . - .Lshared2
    .long _start - .
    .long .L_start_end - _start
    .uleb128 0
    .balign 8, 0
.Lstart_fde_end:

.section .note.GNU-stack,"",@progbits
