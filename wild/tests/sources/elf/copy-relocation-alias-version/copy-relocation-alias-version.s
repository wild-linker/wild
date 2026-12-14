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

// Only the shorter compatibility version is referenced. If the COPY relocation uses the
// larger alias, it must preserve that alias's version so the loader can find it.
.symver values_v2, values@V2

.text
.globl _start
_start:
  mov values_v2, %edi
  mov $60, %eax
  syscall

.section .note.GNU-stack,"",@progbits
