//#AbstractConfig:base
//#Arch:x86_64
//#LinkArgs:-static
//#ExpectSection:.ctf size=4
//#ExpectSection:.BTF size=8
//#ExpectSection:.metadata size=8
//#ExpectSection:.nonalloc_only_group size=4
//#ExpectSym:live

//#Config:gc:base
//#LinkArgs:--gc-sections
//#NoSym:dead
//#NoSym:in_group
//#NoSection:.nonalloc_in_group

//#Config:no-gc:base
//#LinkArgs:--no-gc-sections
//#ExpectSym:dead
//#ExpectSym:in_group
//#ExpectSection:.nonalloc_in_group size=4

// LLD copies `.gnu.warning.*` to the output.
//#Config:gnu-warning:no-gc
//#ReferenceLinkers:bfd
//#NoSection:.gnu.warning.unused

.section .text._start,"ax",@progbits
.globl _start
_start:
  call live
  mov $42, %edi
  mov $60, %eax
  syscall

.section .text.live,"ax",@progbits
.globl live
live:
  ret

.section .text.dead,"ax",@progbits
.globl dead
dead:
  ret

.section .ctf,"",@progbits
.long 0xdff20004

.section .BTF,"",@progbits
.quad 0x18000001eb9f

// GNU ld discards this, but LLD doesn't. Either way, it mustn't keep `dead` alive.
.section .metadata_with_reloc,"",@progbits
.quad dead

.section .metadata,"",@progbits
.quad 0x1234

.section .gnu.warning.unused,"",@progbits
.ascii "unused is deprecated"

.section .text.in_group,"axG",@progbits,grp,comdat
.globl in_group
in_group:
  ret

.section .nonalloc_in_group,"G",@progbits,grp,comdat
.long 1

.section .nonalloc_only_group,"G",@progbits,nonalloc_grp,comdat
.long 2

.section .note.GNU-stack,"",@progbits
