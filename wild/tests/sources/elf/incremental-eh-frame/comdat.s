.section .text.comdat,"axG",@progbits,comdat_function,comdat
.globl comdat_function
.type comdat_function,@function
comdat_function:
.cfi_startproc
    ret
.cfi_endproc
.size comdat_function, .-comdat_function
.section .note.GNU-stack,"",@progbits
