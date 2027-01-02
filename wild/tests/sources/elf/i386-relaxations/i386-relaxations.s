/*
//#AbstractConfig:base
//#Arch: i386
// ld.bfd relaxes addl @gotntpoff(%ebx) to addl $imm instead of leal imm(%reg), %reg (wild matches lld).
// lld doesn't relax R_386_GOT32X in static non-PIE (wild matches ld.bfd).
//#DiffMatchAny:true
//#ExpectInstructions:.text 0x0c mov $-4, %eax
//#ExpectInstructions:.text 0x11 .byte 0xc7, 0xc2; .long -4
//#ExpectInstructions:.text 0x17 .byte 0x81, 0xc2; .long -4
//#ExpectInstructions:.text 0x1d .byte 0xc7, 0xc0; .long -4
//#ExpectInstructions:.text 0x29 mov %gs:0, %eax; .byte 0x81, 0xe8; .long 4
//#ExpectInstructions:.text 0x35 mov %gs:0, %eax; nop; .byte 0x8d, 0x74, 0x26, 0x00
//#ExpectInstructions:.text 0x40 mov %gs:0, %eax; .byte 0x8d, 0xb6; .long 0
//#ExpectInstructions:.text 0x4c .byte 0x8d, 0x05; .long -4; xchg %ax, %ax

//#Config:default:base
//#Mode:static
//#CompArgs:-Wa,--defsym,STATIC=1
//#LinkArgs: --no-gc-sections

//#Config:pie:base
//#Mode:dynamic
//#LinkArgs: -pie --no-gc-sections
*/

.section .text
.global _start
.global tls_var
.global ___tls_get_addr

_start:
    mov $1, %eax
    mov $42, %ebx
    int $0x80

relaxation_tests:
    # R_386_TLS_IE (movl %eax)
    .byte 0xa1
.Ltls_ie_mov_eax:
    .long 0

    # R_386_TLS_IE (movl %edx)
    .byte 0x8b, 0x15
.Ltls_ie_mov_edx:
    .long 0

    # R_386_TLS_IE (addl %edx)
    .byte 0x03, 0x15
.Ltls_ie_add_edx:
    .long 0

    # R_386_TLS_GOTIE (movl %eax)
    .byte 0x8b, 0x83
.Ltls_gotie_mov:
    .long 0

    # R_386_TLS_GOTIE (addl %eax)
    .byte 0x03, 0x83
.Ltls_gotie_add:
    .long 0

    # R_386_TLS_GD
    .byte 0x8d, 0x04, 0x1d
.Ltls_gd:
    .long 0
    .byte 0xe8
.Ltls_gd_call:
    .long -4

    # R_386_TLS_LDM (PLT call)
    .byte 0x8d, 0x83
.Ltls_ldm_plt:
    .long 0
    .byte 0xe8
.Ltls_ldm_plt_call:
    .long -4

    # R_386_TLS_LDM (GOT call)
    .byte 0x8d, 0x83
.Ltls_ldm_got:
    .long 0
    .byte 0xff, 0x93
.Ltls_ldm_got_call:
    .long 0

    # R_386_TLS_GOTDESC + R_386_TLS_DESC_CALL
    .byte 0x8d, 0x83
.Ltls_gotdesc:
    .long 0
.Ltls_desc_call:
    .byte 0xff, 0x10

    # R_386_GOT32X (movl (%ebx), %eax)
    .byte 0x8b, 0x83
.Lgot32x_mov_ebx:
    .long 0

.ifdef STATIC
    # R_386_GOT32X (movl abs, %eax)
    .byte 0x8b, 0x05
.Lgot32x_mov_abs:
    .long 0
.endif

    # R_386_GOT32X (addl %eax)
    .byte 0x03, 0x83
.Lgot32x_add:
    .long 0

    # R_386_GOT32X (cmpl %eax)
    .byte 0x3b, 0x83
.Lgot32x_cmp:
    .long 0

    # R_386_GOT32X (pushl)
    .byte 0xff, 0xb3
.Lgot32x_push:
    .long 0

    # R_386_GOT32X (calll)
    .byte 0xff, 0x93
.Lgot32x_call:
    .long 0

    # R_386_GOT32X (jmpl)
    .byte 0xff, 0xa3
.Lgot32x_jmp:
    .long 0

___tls_get_addr:
    ret

target_func:
    ret

.section .tdata,"awT",@progbits
tls_var:
    .long 7

.reloc .Ltls_ie_mov_eax, R_386_TLS_IE, tls_var
.reloc .Ltls_ie_mov_edx, R_386_TLS_IE, tls_var
.reloc .Ltls_ie_add_edx, R_386_TLS_IE, tls_var
.reloc .Ltls_gotie_mov, R_386_TLS_GOTIE, tls_var
.reloc .Ltls_gotie_add, R_386_TLS_GOTIE, tls_var
.reloc .Ltls_gd, R_386_TLS_GD, tls_var
.reloc .Ltls_gd_call, R_386_PLT32, ___tls_get_addr
.reloc .Ltls_ldm_plt, R_386_TLS_LDM, tls_var
.reloc .Ltls_ldm_plt_call, R_386_PLT32, ___tls_get_addr
.reloc .Ltls_ldm_got, R_386_TLS_LDM, tls_var
.reloc .Ltls_ldm_got_call, R_386_GOT32, ___tls_get_addr
.reloc .Ltls_gotdesc, R_386_TLS_GOTDESC, tls_var
.reloc .Ltls_desc_call, R_386_TLS_DESC_CALL, tls_var
.reloc .Lgot32x_mov_ebx, R_386_GOT32X, target_func
.ifdef STATIC
.reloc .Lgot32x_mov_abs, R_386_GOT32X, target_func
.endif
.reloc .Lgot32x_add, R_386_GOT32X, target_func
.reloc .Lgot32x_cmp, R_386_GOT32X, target_func
.reloc .Lgot32x_push, R_386_GOT32X, target_func
.reloc .Lgot32x_call, R_386_GOT32X, target_func
.reloc .Lgot32x_jmp, R_386_GOT32X, target_func
