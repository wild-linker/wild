//#Arch:x86_64
//#RequiresGlibc:true
//#Mode:dynamic
//#Shared:lib.s
//#LinkSoArgs:--version-script=./versions.map
//#LinkArgs:-no-pie -z now
// LLD names the COPY relocation after the weak alias, so only 8 bytes of `large` get copied.
//#ReferenceLinkers:bfd
//#DiffIgnore:.dynamic.DT_NEEDED

// Only the weak alias is referenced. The library reads the second half of its larger non-weak
// alias, which has a version that we don't reference.

.text
.globl _start
_start:
  mov small, %rbx
  call get_second
  mov %eax, %edi
  mov $60, %eax
  syscall

.section .note.GNU-stack,"",@progbits
