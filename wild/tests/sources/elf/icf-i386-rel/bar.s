.section .rodata.str1.1,"aMS",@progbits,1
    .asciz "same"
    .asciz "bar"

.section .text.bar,"ax",@progbits
.globl bar
.type bar,@function
bar:
    mov $.rodata.str1.1+5, %eax
    ret
