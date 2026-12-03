// A reference to a string-merge section via its section symbol with an addend that takes the
// offset outside the section must be rejected rather than searching backwards forever.
//#Arch:x86_64
//#ReferenceLinkers:lld
//#LinkArgs:-no-pie
//#ExpectErrorWild:Merge-string offset 0xfffffffffffffffc is outside its input section of size 0x3

.section .text,"ax",@progbits
.globl _start
_start:
  ret

.section .rodata.str1.1,"aMS",@progbits,1
  .asciz "xy"

.section .data.retain,"awR",@progbits
  .long .rodata.str1.1 - . - 4

.section .note.GNU-stack,"",@progbits
