// Checks that we report an error, rather than panicking, for an FDE with an invalid CIE pointer
// that comes after a valid FDE for a section that we load. This used to panic, because after the
// error we still processed work for the object, even though its frames hadn't been recorded.
//
// No reference linkers: GNU ld only warns about the bad FDE and still links, while LLD rejects it
// with a different message ("invalid CIE reference").
//#Arch:x86_64
//#LinkArgs:-static
//#ReferenceLinkers:
//#ExpectError:FDE referenced CIE at

    .section .text._start,"ax",@progbits
    .globl _start
_start:
    nop
.Lend:

    .section .eh_frame,"a",@progbits
.Lcie:
    .long .Lcie_end - .Lcie_id
.Lcie_id:
    .long 0
    .byte 1
    .asciz "zR"
    .uleb128 1
    .sleb128 -8
    .byte 16
    .uleb128 1
    .byte 0x1b
    .balign 8
.Lcie_end:

    .long .Lfde1_end - .Lfde1_id
.Lfde1_id:
    .long .Lfde1_id - .Lcie
    .long _start - .
    .long .Lend - _start
    .uleb128 0
    .balign 8
.Lfde1_end:

    // The CIE pointer of this FDE doesn't lead to a CIE.
    .long .Lfde2_end - .Lfde2_id
.Lfde2_id:
    .long 4
    .long _start - .
    .long .Lend - _start
    .uleb128 0
    .balign 8
.Lfde2_end:
