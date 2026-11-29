// A positive addend that points past the end of a string-merge section must be rejected. The
// signed overflow check can't catch this one, since the addend is a valid u64. GNU ld exits
// 0 on it, so we don't compare against it.
//#Arch:x86_64
//#ReferenceLinkers:lld
//#LinkArgs:-no-pie
//#ExpectErrorWild:Merge-string offset 0x4 is outside its input section of size 0x3

.section .text,"ax",@progbits
.globl _start
_start:
  ret

.section .rodata.str1.1,"aMS",@progbits,1
  .asciz "xy"

.section .data.retain,"awR",@progbits
  .long .rodata.str1.1 + 4 - .

.section .note.GNU-stack,"",@progbits
