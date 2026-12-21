// A relocatable link of two copies of the same COMDAT group discards one copy of the function, but
// may keep its FDE with a pc-begin relocation that has no symbol. A final link of that output must
// drop that FDE rather than fail.

//#Arch:x86_64
//#Relocatable:left.s,right.s
//#LinkArgs:-no-pie

.text
.globl _start
_start:
  call comdat_value
  mov %eax, %edi
  mov $60, %eax
  syscall
.section .note.GNU-stack,"",@progbits
