//#AbstractConfig:base
//#Arch:x86_64
//#ReferenceLinkers:lld
//#LinkArgs:-pie --no-dynamic-linker --eh-frame-hdr
// LLD retains both FDEs, whereas Wild discards the folded function's FDE.
//#DiffEnabled:false

//#Config:none:base

//#Config:all:base
//#LinkArgs:--icf=all

// Absolute LSDA pointers need dynamic relocations, including in a discarded FDE.
.section .eh_frame,"aw",@progbits

.section .text.f,"ax",@progbits
.globl f
.type f,@function
f:
    .cfi_startproc
    .cfi_lsda 0, lsda
    ret
    .cfi_endproc
.size f, . - f

.section .text.g,"ax",@progbits
.globl g
.type g,@function
g:
    .cfi_startproc
    .cfi_lsda 0, lsda
    ret
    .cfi_endproc
.size g, . - g

.section .text._start,"ax",@progbits
.globl _start
_start:
    call f
    call g
    mov $60, %eax
    mov $42, %edi
    syscall

.section .data,"aw",@progbits
lsda:
    .quad 0

.section .note.GNU-stack,"",@progbits
