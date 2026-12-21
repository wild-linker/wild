// Checks that we merge CIEs whose relocations need dynamic relocations, and that we give back the
// space in .rela.dyn that we allocated for the copies that we don't write. Compilers don't emit
// such CIEs for x86_64, so `.eh_frame` is written by hand here: the personality pointer is absolute
// (encoding 0), and the section is writable.
//#AbstractConfig:base
//#Arch:x86_64
//#Object:second.s
// GNU ld writes no relocation for the personality pointer here, so we only check our own output.
//#ReferenceLinkers:

//#Config:pie:base
//#LinkArgs:-pie --no-dynamic-linker --eh-frame-hdr
// One CIE of 32 bytes, two FDEs of 24 bytes and the terminator, and one relative relocation.
//#ExpectSection:.eh_frame size=84
//#ExpectSection:.rela.dyn size=24

//#Config:one-group:pie
//#WildExtraLinkArgs:--no-threads

//#Config:static:base
//#LinkArgs:-static --eh-frame-hdr
//#ExpectSection:.eh_frame size=84

.section .text.pers,"ax",@progbits
.globl pers
.type pers, @function
pers:
    ret

.section .text._start,"ax",@progbits
.globl _start
_start:
    call second
    mov $60, %eax
    mov $42, %edi
    syscall
.Lend:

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
    .long _start - .
    .long .Lend - _start
    .uleb128 0
    .balign 8, 0
.Lfde_end:

.section .note.GNU-stack,"",@progbits
