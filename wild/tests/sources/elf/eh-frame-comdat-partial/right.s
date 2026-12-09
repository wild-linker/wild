// A function outside the group, so that this object's .eh_frame has a live FDE before the FDE of the
// group's function.
.text
.type right_function, @function
right_function:
  .cfi_startproc
  ret
  .cfi_endproc

.section .text.comdat_value,"axG",@progbits,comdat_value,comdat
.globl comdat_value
.type comdat_value, @function
comdat_value:
  .cfi_startproc
  mov $42, %eax
  ret
  .cfi_endproc
.section .note.GNU-stack,"",@progbits
