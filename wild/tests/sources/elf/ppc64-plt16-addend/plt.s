.abiversion 2

.text

.globl call_plt16_addend
.type call_plt16_addend, @function
call_plt16_addend:
  addis 2, 12, .TOC.-call_plt16_addend@ha
  addi 2, 2, .TOC.-call_plt16_addend@l
  .localentry call_plt16_addend, .-call_plt16_addend
  mflr 0
  std 0, 16(1)
  stdu 1, -32(1)
  std 2, 24(1)
  addis 12, 2, callee+8@plt@ha
  ld 12, callee+8@plt@l(12)
  mtctr 12
  bctrl
  ld 2, 24(1)
  addi 1, 1, 32
  ld 0, 16(1)
  mtlr 0
  blr
.size call_plt16_addend, .-call_plt16_addend

.section .note.GNU-stack,"",@progbits
