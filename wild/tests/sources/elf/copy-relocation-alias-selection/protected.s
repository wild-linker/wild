.data
.globl small, large
.protected large
.type small,@object
.size small,8
.type large,@object
.size large,16
small:
large:
  .quad 42, 2

.section .note.GNU-stack,"",@progbits
