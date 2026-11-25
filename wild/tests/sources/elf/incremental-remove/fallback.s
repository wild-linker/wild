.section .text,"ax",@progbits
.globl helper
helper:
    mov $35, %eax
    ret
.size helper,.-helper
.globl datum
.section .data,"aw",@progbits
datum:
    .long 1
.size datum,.-datum
.section .note.GNU-stack,"",@progbits
