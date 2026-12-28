.data

// The weak alias is larger than the non-weak one.
.weak big
.globl small
.type big,@object
.size big,16
.type small,@object
.size small,8
big:
small:
  .quad 1, 2
