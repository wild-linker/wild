

.text
.globl second
.type second,@function
second:
  .cfi_startproc
  lea comdat_fn(%rip), %rax
  ret
  .cfi_endproc

.section .text.comdat_fn,"axG",@progbits,comdat_fn,comdat
.weak comdat_fn
.type comdat_fn,@function
comdat_fn:
  .cfi_startproc
  ret
  .cfi_endproc

.section .note.GNU-stack,"",@progbits
