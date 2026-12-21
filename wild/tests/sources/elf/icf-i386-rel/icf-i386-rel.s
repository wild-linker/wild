//#AbstractConfig:base
//#Arch:i386
//#Compiler:clang
//#Object:bar.s
//#LinkArgs:-static -no-pie

//#Config:none:base

//#Config:all:base
// LLD folds these functions with --icf=all. BFD supplies the unfolded reference.
//#ReferenceLinkers:bfd
//#WildExtraLinkArgs:--icf=all

// Both section symbols point at "same". The implicit addends select different strings.
.section .rodata.str1.1,"aMS",@progbits,1
    .asciz "same"
    .asciz "foo"

.section .text.foo,"ax",@progbits
.globl foo
.type foo,@function
foo:
    mov $.rodata.str1.1+5, %eax
    ret

.text
.globl _start
_start:
    mov $1, %ebx
    call foo
    cmpb $'f', (%eax)
    jne .Lexit
    call bar
    cmpb $'b', (%eax)
    jne .Lexit
    mov $42, %ebx
.Lexit:
    mov $1, %eax
    int $0x80
