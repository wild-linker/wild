.abiversion 2

.text

# Finds `toc_one` relative to the TOC pointer, which the global entry point computes from r12.
.globl add_one_toc
.type add_one_toc, @function
add_one_toc:
0:
  addis 2, 12, .TOC.-0b@ha
  addi 2, 2, .TOC.-0b@l
  .localentry add_one_toc, .-add_one_toc
  addis 9, 2, toc_one@toc@ha
  ld 9, toc_one@toc@l(9)
  add 3, 3, 9
  blr
.size add_one_toc, .-add_one_toc

.data
.balign 8
toc_one:
  .quad 1
