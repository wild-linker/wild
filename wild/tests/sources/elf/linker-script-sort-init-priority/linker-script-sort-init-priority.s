//#Arch:x86_64
//#ReferenceLinkers:lld
//#LinkArgs:--script=./linker-script-sort-init-priority.ld --gc-sections -no-pie -e _start
//#RunEnabled:false
//#ExpectSectionBytes:.init_array=0x01000000020000000300000004000000 0..16

.section .init_array.300,"aw",@init_array
  .long 3
.section .init_array.100,"aw",@init_array
  .long 1
.section .init_array.200,"aw",@init_array
  .long 2
.section .init_array,"aw",@init_array
  .long 4

.section .text,"ax",@progbits
.globl _start
_start:
  ret
.section .note.GNU-stack,"",@progbits
