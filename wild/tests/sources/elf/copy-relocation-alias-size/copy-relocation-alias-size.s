//#Arch:x86_64
//#Mode:dynamic
//#Shared:copy-relocation-alias-size-lib.s
//#LinkArgs:-no-pie -z now
//#ReferenceLinkers:bfd
//#DiffIgnore:.dynamic.DT_NEEDED
// GNU ld gives each non-weak alias its own copy relocation, whereas we copy-relocate only the
// largest alias at each address, so references to the smaller aliases differ.
//#DiffIgnore:rel.missing-copy-relocation.R_X86_64_32S
//#ExpectWarningWild:Multiple non-weak symbols at the same address have copy relocations
// One thread makes the order of copy relocation requests reproducible.
//#WildExtraLinkArgs:--threads=1

// The larger alias is referenced first in one pair and last in the other, so taking either the
// first or the last request truncates one of them.

.text
.globl _start
_start:
  mov foo+8, %rax
  mov baz, %rcx
  mov bar, %rdx
  mov qux+8, %rsi

  mov $1, %edi
  cmp $2, %rax
  jne exit
  mov $2, %edi
  cmp $4, %rsi
  jne exit
  mov $3, %edi
  cmp $1, %rdx
  jne exit
  mov $4, %edi
  cmp $3, %rcx
  jne exit
  mov $42, %edi
exit:
  mov $60, %eax
  syscall

.section .note.GNU-stack,"",@progbits
