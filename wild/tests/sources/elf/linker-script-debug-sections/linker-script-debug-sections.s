//#AbstractConfig:base
//#Arch:x86_64
//#LinkArgs:-static
//#Object:linker-script-debug-sections-2.s
//#LinkerScript:linker-script-debug-sections.ld
//#ReferenceLinkers:bfd,lld
//#DiffIgnore:section.debug_*
//#ExpectSection:.BTF size=8

//#AbstractConfig:keep-debug:base
//#ExpectSection:.debug_info size=24
//#ExpectSection:.debug_line size=16
//#ExpectSection:.debug_str
//#ExpectSectionBytes:.debug_sorted=0x1111111122222222 0..8

//#Config:gc:keep-debug
//#LinkArgs:--gc-sections
//#NoSym:dead

//#Config:no-gc:keep-debug
//#LinkArgs:--no-gc-sections
//#ExpectSym:dead

//#Config:compress:gc
//#ReferenceLinkers:
//#LinkArgs:--compress-debug-sections=zlib

//#AbstractConfig:strip-debug:base
//#LinkArgs:--strip-debug
//#NoSection:.debug_info
//#NoSection:.debug_line
//#NoSection:.debug_str
//#NoSection:.debug_sorted

//#Config:strip-debug-gc:strip-debug
//#LinkArgs:--gc-sections
//#NoSym:dead

//#Config:strip-debug-no-gc:strip-debug
//#LinkArgs:--no-gc-sections
//#ExpectSym:dead

.section .text._start,"ax",@progbits
.globl _start
_start:
  call in_group
  mov $42, %edi
  mov $60, %eax
  syscall

.section .text.dead,"ax",@progbits
.globl dead
dead:
  ret

.section .text.in_group,"axG",@progbits,grp,comdat
.weak in_group
in_group:
  ret

.section .debug_info,"",@progbits
.quad _start
.quad dead

.section .debug_line,"",@progbits
.quad .text.in_group

.section .debug_str,"MS",@progbits,1
.asciz "foo"

.section .debug_sorted.b,"",@progbits
.long 0x22222222
.zero 60

.section .BTF,"",@progbits
.quad 0x18000001eb9f

.section .note.GNU-stack,"",@progbits
