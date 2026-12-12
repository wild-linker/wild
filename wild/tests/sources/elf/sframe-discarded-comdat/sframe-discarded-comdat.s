// Both this file and copy.s define `f` in the same COMDAT group, and both have an SFrame FDE for
// it. We keep the copy in this file, so the FDE in copy.s refers to a discarded section. We should
// drop that FDE rather than fail. The SFrame data is written by hand (version 2), so that this test
// doesn't depend on which SFrame version the assembler writes.

//#Arch:x86_64
//#Object:copy.s
//#LinkArgs:-no-pie
//#WildExtraLinkArgs:--wild-experimental-sframe
// GNU ld 2.46 no longer reads SFrame version 2, and LLD rejects the reference to the discarded
// section.
//#ReferenceLinkers:

.text
.globl _start
_start:
  call f
  mov %eax, %edi
  mov $60, %eax
  syscall

.section .text.f,"axG",@progbits,f,comdat
.globl f
.type f, @function
f:
.Lf_start:
  mov $42, %eax
  ret
.Lf_end:
.size f, .-f

.section .sframe,"a",@0x6ffffff4 # SHT_GNU_SFRAME
.p2align 2
  # Header
  .short 0xdee2 # Magic
  .byte 2 # Version
  .byte 4 # Flags: function start is PC-relative
  .byte 3 # ABI: AMD64, little endian
  .byte 0 # CFA fixed FP offset
  .byte -8 # CFA fixed RA offset
  .byte 0 # Auxiliary header length
  .long 1 # Number of FDEs
  .long 1 # Number of FREs
  .long 3 # Length of FRE data
  .long 0 # Offset of FDEs
  .long 20 # Offset of FREs
  # FDE for f
  .long .Lf_start - .
  .long .Lf_end - .Lf_start
  .long 0 # Offset of first FRE
  .long 1 # Number of FREs
  .byte 0 # FRE start addresses are 1 byte
  .byte 0 # Repetitive block size
  .short 0 # Padding
  # FRE: from the start of f, CFA = SP + 8
  .byte 0
  .byte 0x03 # CFA based on SP, 1 offset of 1 byte
  .byte 8

.section .note.GNU-stack,"",@progbits
