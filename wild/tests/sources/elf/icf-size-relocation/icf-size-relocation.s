//#AbstractConfig:base
//#Arch:x86_64
//#Object:data.s
//#LinkArgs:-static

//#Config:none:base

//#Config:all:base
// LLD also folds these size relocations incorrectly. BFD supplies the unfolded reference.
//#ReferenceLinkers:bfd
//#WildExtraLinkArgs:--icf=all

.section .text.f,"ax",@progbits
.globl f
.type f,@function
f:
    mov $a@SIZE, %eax
    ret
.size f, . - f

.section .text.g,"ax",@progbits
.globl g
.type g,@function
g:
    mov $b@SIZE, %eax
    ret
.size g, . - g

.section .text._start,"ax",@progbits
.globl _start
_start:
    call f
    cmp $4, %eax
    jne .Lfail
    call g
    cmp $8, %eax
    jne .Lfail
    mov $42, %edi
    jmp .Lexit
.Lfail:
    mov $1, %edi
.Lexit:
    mov $60, %eax
    syscall

.section .note.GNU-stack,"",@progbits
