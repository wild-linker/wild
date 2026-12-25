.abiversion 2

.text

# Finds `one` relative to the TOC pointer, which the global entry point computes from r12.
.globl add_one
.type add_one, @function
add_one:
0:
  addis 2, 12, .TOC.-0b@ha
  addi 2, 2, .TOC.-0b@l
  .localentry add_one, .-add_one
  addis 9, 2, one@toc@ha
  ld 9, one@toc@l(9)
  add 3, 3, 9
  blr
.size add_one, .-add_one

.data
.balign 8
one:
  .quad 1
