//#AbstractConfig:base
//#Arch:x86_64
//#LinkArgs:-static
// TODO
//#DiffIgnore:section.__patchable_function_entries.link

//#Config:gc:base
//#LinkArgs:--gc-sections
//#ExpectSym:live
//#NoSym:dead
//#ExpectSection:__patchable_function_entries size=16

//#Config:no-gc:base
//#LinkArgs:--no-gc-sections
//#ExpectSym:live
//#ExpectSym:dead
//#ExpectSection:__patchable_function_entries size=24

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

.section __patchable_function_entries,"awo",@progbits,_start
.quad _start
.section __patchable_function_entries,"awo",@progbits,live
.quad live
.section __patchable_function_entries,"awo",@progbits,dead
.quad dead

.section .note.GNU-stack,"",@progbits
