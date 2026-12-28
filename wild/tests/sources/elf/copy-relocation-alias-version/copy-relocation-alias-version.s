//#Arch:x86_64
//#RequiresGlibc:true
//#Mode:dynamic
//#Shared:lib.s
//#LinkSoArgs:--version-script=./versions.map
//#LinkArgs:-no-pie
//#DiffIgnore:.dynamic.DT_NEEDED
// Wild exports both aliases; BFD and LLD only export the referenced version.
//#DiffIgnore:version.values
//#DiffIgnore:dynsym.values.section

// A program using only the shorter compatibility version must still run with an older
// library that doesn't provide the larger alias.
//#Contains:VALUES_2
//#DoesNotContain:VALUES_3
.symver values_v2, values@VALUES_2

.text
.globl _start
_start:
  mov values_v2, %edi
  mov $60, %eax
  syscall

.section .note.GNU-stack,"",@progbits
