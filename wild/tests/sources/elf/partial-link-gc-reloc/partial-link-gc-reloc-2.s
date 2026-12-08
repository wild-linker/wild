.section .text.feature_leaf,"ax",@progbits
.globl feature_leaf
.type feature_leaf,@function
feature_leaf:
  mov $42, %eax
  ret
.size feature_leaf, .-feature_leaf

.section .note.GNU-stack,"",@progbits
