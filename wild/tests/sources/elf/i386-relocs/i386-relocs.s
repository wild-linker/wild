/*
//#AbstractConfig:base
//#Arch: i386
// LLD does not support R_386_SIZE32.
//#ReferenceLinkers:bfd
// i386 relaxations aren't implemented yet.
//#DiffIgnore:rel.extra-plt-got
//#DiffIgnore:rel.match_failed.R_386_TLS_GOTIE
//#DiffIgnore:literal-byte-mismatch

//#Config:default:base
//#Mode:static
//#LinkArgs: --no-relax --no-gc-sections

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

//#Config:got32-abs:default
//#Object:got32-abs.s

//#Config:pie:base
//#Mode:dynamic
//#LinkArgs: -pie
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
.global target
    ret

reloc_tests:
    .byte 0xe8
.Lplt32:
    .long -4

    .byte 0x0f, 0xaf, 0x83    # imul disp32(%ebx), %eax (not relaxed by bfd)
.Lgot32x:
    .long 0

    .byte 0x8d, 0x83          # leal disp32(%ebx), %eax
.Lgotoff:
    .long 0

.Lnone:
    nop

.Lpc16_target:
    .word 0
.Lpc16:
    .word -2

    .byte 0xeb                # jmp rel8
.Lpc8:
    .byte -1
.Lpc8_target:
    nop

    # TLS relocations
    .byte 0xb8                # movl $tls_var@ntpoff, %eax
.Ltls_le:
    .long 0

    .byte 0xb8                # movl $-tls_var@ntpoff, %eax (R_386_TLS_LE_32)
.Ltls_le_32:
    .long 0

    .byte 0x8b, 0x83          # movl tls_var@gotntpoff(%ebx), %eax
.Ltls_gotie:
    .long 0

    .byte 0x8d, 0x80          # leal tls_var@dtpoff(%eax), %eax
.Ltls_ldo32:
    .long 0

.section .tdata,"awT",@progbits
.globl tls_var
tls_var:
    .long 7

.section .data
.global ptr
ptr:
    .long target

.global sized_data
.type sized_data,@object
.size sized_data,12
sized_data:
    .long 1, 2, 3

.equ abs16, 0x1234
.equ abs8, 0x12

.section .rodata
.Lsize32:
    .long 0
.Lreloc8:
    .byte 3
.Lreloc16:
    .word 2

.reloc .Lreloc, R_386_PC32, target
.reloc .Lreloc2, R_386_GOT32, target
.reloc .Lplt32, R_386_PLT32, target
.reloc .Lgot32x, R_386_GOT32X, target
.reloc .Lgotoff, R_386_GOTOFF, sized_data
.reloc .Lnone, R_386_NONE, target
.reloc .Lsize32, R_386_SIZE32, sized_data
.reloc .Lreloc8, R_386_8, abs8
.reloc .Lreloc16, R_386_16, abs16
.reloc .Lpc16, R_386_PC16, .Lpc16_target
.reloc .Lpc8, R_386_PC8, .Lpc8_target
.reloc .Ltls_le, R_386_TLS_LE, tls_var
.reloc .Ltls_le_32, R_386_TLS_LE_32, tls_var
.reloc .Ltls_gotie, R_386_TLS_GOTIE, tls_var
.reloc .Ltls_ldo32, R_386_TLS_LDO_32, tls_var
