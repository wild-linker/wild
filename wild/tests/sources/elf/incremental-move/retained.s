.text
.globl archived
.type archived,@function
archived:
    mov answer@GOTPCREL(%rip), %rax
    cmp pointer(%rip), %rax
    jne .Lbad
    jmp *%rax
.Lbad:
    mov $100, %eax
    ret
.size archived,.-archived
.data
pointer:
    .quad answer
.section .note.GNU-stack,"",@progbits
