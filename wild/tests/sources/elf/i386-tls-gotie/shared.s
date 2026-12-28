.section .tdata,"awT",@progbits
// Give value a nonzero offset so R_386_TLS_TPOFF needs an implicit addend.
    .long 10
value:
    .long 42

.text
.globl get_value
.type get_value,@function
get_value:
    call 1f
1:
    popl %eax
    addl $_GLOBAL_OFFSET_TABLE_ + (. - 1b), %eax
    movl value@gotntpoff(%eax), %eax
    movl %gs:(%eax), %eax
    ret
