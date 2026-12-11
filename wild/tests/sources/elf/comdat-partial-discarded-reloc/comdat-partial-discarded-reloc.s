// A relocatable link with -X must cope with relocations that refer to a local symbol in a
// duplicate COMDAT member that we discard. GCC's assembler puts .eh_frame outside the group, so the
// FDE for the discarded copy of `comdat_fn` refers to the section symbol of the discarded section.
// Previously we flagged that section symbol for output and failed with "Symbol is in a section that
// we didn't load".

//#Arch:x86_64
//#Object:duplicate.s
//#LinkArgs:-r -X
//#RunEnabled:false
//#DiffEnabled:false
//#ExpectSym:comdat_fn
//#ExpectSym:first
//#ExpectSym:second
//#ExpectSection:.group type=17
//#ExpectSection:.eh_frame

.text
.globl first
.type first,@function
first:
  .cfi_startproc
  lea comdat_fn(%rip), %rax
  ret
  .cfi_endproc

.section .text.comdat_fn,"axG",@progbits,comdat_fn,comdat
.weak comdat_fn
.type comdat_fn,@function
comdat_fn:
  .cfi_startproc
  ret
  .cfi_endproc

.section .note.GNU-stack,"",@progbits
