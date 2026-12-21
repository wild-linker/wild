//#AbstractConfig:base
//#Arch:x86_64
//#LinkArgs:-shared --defsym alias=g
//#ExpectSym:alias section=".text",type=func
//#ExpectDynSym:alias section=".text",type=func
//#RunDynSym:alias

//#Config:none:base

//#Config:all:base
//#ReferenceLinkers:lld
//#LinkArgs:--icf=all

.section .text.f,"ax",@progbits
.globl f
.type f,@function
f:
    mov $42, %eax
    ret
.size f, . - f

.section .text.g,"ax",@progbits
.globl g
.type g,@function
g:
    mov $42, %eax
    ret
.size g, . - g

.section .note.GNU-stack,"",@progbits
