/*
//#Config:default
//#Arch: i386
//#Mode:static
//#LinkArgs: -no-pie --no-relax

//#Config:emit-relocs:default
//#LinkArgs: --emit-relocs
//#DiffIgnore:rel.reference_failed.*
//#ExpectSection: .rel.text
//#NoSection: .rela.text
//#ExpectReloc: .text target=target,offset=1,type=2

//#Config:relocatable:default
//#RunEnabled:false
//#LinkArgs: -r
//#ExpectSection: .rel.text
//#NoSection: .rela.text
//#ExpectReloc: .text target=target,offset=1,type=2

//#Config:pie
//#Arch: i386
//#Mode:dynamic
//#LinkArgs: -pie --no-relax --no-gc-sections
//#ExpectSection: .rel.dyn
//#NoSection: .rela.dyn
//#ExpectReloc: .rel.dyn at=ptr,target="",type=8
*/

.section .text
.global _start

_start:
    .byte 0xe8
.Lreloc:
    .long -4

    call .Lpic
.Lpic:
    pop %ebx
    add $_GLOBAL_OFFSET_TABLE_ + (. - .Lpic), %ebx

    .byte 0x8b, 0x83          # movl disp32(%ebx), %eax
.Lreloc2:
    .long 0

    mov $1, %eax
    mov $42, %ebx
    int $0x80

target:
    ret

.section .data
.global ptr
ptr:
    .long target

.equ abs16, 0x1234

.section .rodata
.Lreloc16:
    .word 2

.reloc .Lreloc, R_386_PC32, target
.reloc .Lreloc2, R_386_GOT32, target
.reloc .Lreloc16, R_386_16, abs16
