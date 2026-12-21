//#Config:default
//#Arch:x86_64
//#CompArgs:-fno-PIE
//#LinkArgs:-no-pie --no-gc-sections --build-id=none
//#LinkerScript:orphan-low-base.ld
//#ReferenceLinkers:bfd,lld
//#RunEnabled:false
//#DiffEnabled:false
//#NoProgramHeader:PHDR
//#ExpectProgramHeader:LOAD flags=RX,sections=[.text,*],offset=0x1010,vaddr=0x10,file-size=1,mem-size=1
//#ExpectSym:_start address=0x10
//#ExpectSection:.text address=0x10

.section .text,"ax",@progbits
.globl _start
.type _start,@function
_start:
    ret
.size _start, .-_start

.section .note.GNU-stack,"",@progbits
