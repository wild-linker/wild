//#AbstractConfig:base
//#Arch:x86_64
//#LinkArgs:-static

//#Config:none:base

//#Config:all:base
// LLD incorrectly folds these functions with --icf=all.
//#ReferenceLinkers:bfd
//#WildExtraLinkArgs:--icf=all

// The symbol offsets plus addends are equal, but the addends apply to GOT entries.
.data
.globl a, b
// Make byte 1 of &b even and byte 0 of &a odd so they always differ.
.p2align 9
b:
    .byte 0
a:
    .byte 0

.section .text.f,"ax",@progbits
f:
    movzbl a@GOTPCREL(%rip), %eax
    ret

.section .text.g,"ax",@progbits
g:
    movzbl b@GOTPCREL+1(%rip), %eax
    ret

.section .text._start,"ax",@progbits
.globl _start
_start:
    call f
    lea a(%rip), %rcx
    cmp %cl, %al
    jne .Lfail
    call g
    lea b(%rip), %rcx
    cmp %ch, %al
    jne .Lfail
    mov $42, %edi
    jmp .Lexit
.Lfail:
    mov $1, %edi
.Lexit:
    mov $60, %eax
    syscall

.section .note.GNU-stack,"",@progbits
