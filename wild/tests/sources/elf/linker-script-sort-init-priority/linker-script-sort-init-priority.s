//#Arch:x86_64
//#ReferenceLinkers:lld
//#LinkArgs:--script=./linker-script-sort-init-priority.ld --gc-sections -no-pie -e _start
//#RunEnabled:false
//#ExpectSectionBytes:.init_array=0x0100000000000000020000000000000003000000000000000400000000000000 0..32

.section .init_array.300,"aw",@init_array
  .p2align 3
  .quad 3
.section .init_array.100,"aw",@init_array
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
