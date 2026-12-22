//#AbstractConfig:base
//#Arch:x86_64
//#LinkArgs:-no-pie -e _start
//#RunEnabled:false

//#Config:bounds:base
//#LinkerScript:bounds.ld
//#ExpectSym:__init_array_start address=0x402000
//#ExpectSym:__init_array_end address=0x402020

//#Config:location-counter:base
//#LinkerScript:location-counter.ld
//#ExpectProgramHeader:LOAD sections=[.init_array],vaddr=0x402000,file-size=32,mem-size=32

//#AbstractConfig:ordered:base
//#ExpectSectionBytes:.init_array=0x0100000000000000020000000000000003000000000000000400000000000000

//#Config:default:ordered
// BFD puts the unsuffixed .init_array first when both patterns are sorted together.
//#ReferenceLinkers:lld
//#LinkerScript:linker-script-sort-init-priority.ld

//#Config:separate-matchers:ordered
//#LinkerScript:separate-matchers.ld

//#Config:mixed-patterns:ordered
//#LinkerScript:mixed-patterns.ld

.section .init_array.300,"aw",@init_array
  .p2align 3
  .quad 3
.section .init_array.99,"aw",@init_array
  .p2align 3
  .quad 1
.section .init_array.200,"aw",@init_array
  .p2align 3
  .quad 2
.section .init_array,"aw",@init_array
  .p2align 3
  .quad 4

.section .text,"ax",@progbits
.globl _start
_start:
  ret
.section .note.GNU-stack,"",@progbits
