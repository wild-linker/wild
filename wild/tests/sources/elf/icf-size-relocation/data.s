.section .data,"aw",@progbits
.globl a, b
.type a,@object
.type b,@object
a:
b:
    .zero 8
.size a, 4
.size b, 8

.section .note.GNU-stack,"",@progbits
