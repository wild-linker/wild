.abiversion 2

.text
.globl callee
.type callee, @function
callee:
  li 3, 0
  addi 3, 3, 1
  blr
.size callee, .-callee

.section .note.GNU-stack,"",@progbits
