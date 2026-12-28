.data
.globl small
.type small,@object
.size small,8
small:
  .quad 42

.section .tbss,"awT",@nobits
.zero 0x4000
.globl unrelated
.type unrelated,@tls_object
.size unrelated,16
unrelated:
  .zero 16

.section .note.GNU-stack,"",@progbits
