.section .text.far_f,"ax",%progbits
.p2align 2
.globl far_f
.hidden far_f
.type far_f, %function
far_f:
    mov w0, #7
    ret

.section .text.far_g,"ax",%progbits
.p2align 2
.globl far_g
.hidden far_g
.type far_g, %function
far_g:
    mov w0, #7
    ret
