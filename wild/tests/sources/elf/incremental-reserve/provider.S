#ifndef SIZE
#define SIZE 32
#endif
#ifndef ALIGN
#define ALIGN 4
#endif

.section .text.answer,"ax",@progbits
.p2align ALIGN
.globl answer
.type answer,@function
answer:
    mov value(%rip), %eax
    add value+SIZE-4(%rip), %eax
    add constant(%rip), %eax
    add buffer+SIZE-4(%rip), %eax
    ret
    .space SIZE-(.-answer)
.size answer,SIZE

.section .data.value,"aw",@progbits
.p2align ALIGN
.globl value
.type value,@object
value:
    .long 20
    .space SIZE-8
    .long 5
.size value,SIZE

.section .rodata.constant,"a",@progbits
.p2align ALIGN
.globl constant
.type constant,@object
constant:
    .long 17
    .space SIZE-4
.size constant,SIZE

.section .bss.buffer,"aw",@nobits
.p2align ALIGN
.globl buffer
.type buffer,@object
buffer:
    .space SIZE
.size buffer,SIZE
.section .note.GNU-stack,"",@progbits
