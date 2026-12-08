//#Arch:x86_64
//#ReferenceLinkers:lld
//#LinkArgs:-r --gc-sections -u feature_value
//#RunEnabled:false
//#Object:partial-link-gc-reloc-2.s
//#ExpectSym:feature_value
//#ExpectSym:feature_leaf
//#NoSym:dead_feature

.section .text.feature_value,"ax",@progbits
.globl feature_value
.type feature_value,@function
feature_value:
  jmp feature_leaf@PLT
.size feature_value, .-feature_value

.section .text.dead_feature,"ax",@progbits
.globl dead_feature
.type dead_feature,@function
dead_feature:
  mov $99, %eax
  ret
.size dead_feature, .-dead_feature

.section .note.GNU-stack,"",@progbits
