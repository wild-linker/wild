.abiversion 2

.text

# Maintains r2, so the call to `add_one` uses R_PPC64_REL24 and has a nop after it in which to
# restore r2.
.globl call_add_one
.type call_add_one, @function
call_add_one:
0:
  addis 2, 12, .TOC.-0b@ha
  addi 2, 2, .TOC.-0b@l
  .localentry call_add_one, .-call_add_one
  mflr 0
  std 0, 16(1)
  stdu 1, -32(1)
  bl add_one
  nop
  addi 1, 1, 32
  ld 0, 16(1)
  mtlr 0
  blr
.size call_add_one, .-call_add_one
