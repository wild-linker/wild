.data

// Two non-weak aliases with a larger weak alias between them.
.globl first, last
.weak middle
.type first,@object
.size first,8
.type middle,@object
.size middle,16
.type last,@object
.size last,8
first:
middle:
last:
  .quad 1, 2
