.section .tdata,"awT",@progbits
// Give value a nonzero offset so R_386_TLS_DESC needs an implicit addend in word 2.
    .long 10
value:
    .long 42

.text
.globl get_value
.type get_value,@function
get_value:
    pushl %ebx
    call 1f
1:
    popl %ebx
    addl $_GLOBAL_OFFSET_TABLE_ + (. - 1b), %ebx
    leal value@tlsdesc(%ebx), %eax
    call *value@tlscall(%eax)
    movl %gs:(%eax), %eax
    popl %ebx
    ret
