//#Arch:x86_64
//#Archive:unused.s
//#LinkArgs:-no-pie
//#ExpectSym:arr section=".bss",size=160
//#ExpectSection:.bss size=160

// An unloaded archive member must not increase arr's alignment or allocation size.
.comm arr,160,4

.text
.globl _start
_start:
  movb $1, arr(%rip)
  mov $42, %edi
  mov $60, %eax
  syscall

.section .note.GNU-stack,"",@progbits
