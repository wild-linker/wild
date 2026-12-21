// Checks that we merge identical CIEs whose relocations don't refer to a symbol. The personality
// pointer here is an absolute address, with no symbol. This copy also has a relocation that does
// nothing, which doesn't make it different. The personality routine is never called, since nothing
// unwinds.
//#Arch:x86_64
//#Object:second.s
//#LinkArgs:-static -no-pie --eh-frame-hdr
// GNU ld and lld write both copies here, so we only check our own output.
//#ReferenceLinkers:
// One CIE of 32 bytes, two FDEs of 24 bytes and the terminator.
//#ExpectSection:.eh_frame size=84
// The personality pointer in the CIE that we write.
//#ExpectSectionBytes:.eh_frame=0x3412000000000000 18..26

.section .text._start,"ax",@progbits
.globl _start
_start:
    call second
    mov $60, %eax
    mov $42, %edi
    syscall
.L_start_end:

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
    .reloc .Lcie, R_X86_64_NONE
.Lstart_fde:
    .long .Lstart_fde_end - .Lstart_fde - 4
    .long . - .Lcie
    .long _start - .
    .long .L_start_end - _start
    .uleb128 0
    .balign 8, 0
.Lstart_fde_end:

.section .note.GNU-stack,"",@progbits
