.text
.globl absolute
.type absolute,@function
absolute:
    mov %edi, %eax
    neg %eax
    cmovs %edi, %eax
    ret
.size absolute,.-absolute
.section .note.GNU-stack,"",@progbits
