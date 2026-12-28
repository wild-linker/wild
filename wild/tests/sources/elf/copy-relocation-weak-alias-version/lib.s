.data
.weak small
.globl large
.type small,@object
.size small,8
.type large,@object
.size large,16
small:
large:
  .quad 1, 42

.text
.globl get_second
.type get_second,@function
get_second:
  mov large@GOTPCREL(%rip), %rax
  mov 8(%rax), %rax
  ret

.section .note.GNU-stack,"",@progbits
