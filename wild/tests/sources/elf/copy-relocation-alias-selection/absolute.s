.data
.globl small
.type small,@object
.size small,8
small:
  .quad 42

.globl unrelated
.type unrelated,@object
.size unrelated,16
.set unrelated, 0x4000

.section .note.GNU-stack,"",@progbits
