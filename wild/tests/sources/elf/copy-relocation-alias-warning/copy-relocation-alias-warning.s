//#Arch:x86_64
//#Mode:dynamic
//#Shared:copy-relocation-alias-warning-lib.s
//#LinkArgs:-no-pie -z now
// GNU ld and LLD both size the copy relocation from `first`, so only 8 bytes get copied.
//#ReferenceLinkers:
// Both non-weak aliases need copy relocations, so we warn, even though the weak alias that we
// pick for its size is requested between them.
//#ExpectWarningWild:Multiple non-weak symbols at the same address have copy relocations
// One thread makes the order of copy relocation requests reproducible.
//#WildExtraLinkArgs:--threads=1

.text
.globl _start
_start:
  mov first, %rax
  mov middle+8, %rcx
  mov last, %rdx

  mov $1, %edi
  cmp $2, %rcx
  jne exit
  mov $42, %edi
exit:
  mov $60, %eax
  syscall

.section .note.GNU-stack,"",@progbits
