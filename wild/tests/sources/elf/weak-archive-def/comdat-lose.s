.section .text.foo,"axG",@progbits,g,comdat
.weak foo
foo:
  mov $3, %eax
  ret
.section .note.GNU-stack,"",@progbits
