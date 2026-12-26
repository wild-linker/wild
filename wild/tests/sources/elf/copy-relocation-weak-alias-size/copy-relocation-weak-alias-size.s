//#Arch:x86_64
//#Mode:dynamic
//#Shared:copy-relocation-weak-alias-size-lib.s
//#LinkArgs:-no-pie -z now
// GNU ld names the copy relocation after `small`, so only 8 bytes of `big` get copied.
//#ReferenceLinkers:lld
//#DiffIgnore:.dynamic.DT_NEEDED

.text
.globl _start
_start:
  mov big+8, %rax

  mov $1, %edi
  cmp $2, %rax
  jne exit
  mov $42, %edi
exit:
  mov $60, %eax
  syscall

.section .note.GNU-stack,"",@progbits
