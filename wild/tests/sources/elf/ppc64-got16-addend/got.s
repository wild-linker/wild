.abiversion 2

.text

.globl load_got16_addend
.type load_got16_addend, @function
load_got16_addend:
  addis 2, 12, .TOC.-load_got16_addend@ha
  addi 2, 2, .TOC.-load_got16_addend@l
  .localentry load_got16_addend, .-load_got16_addend
  addis 3, 2, pair+8@got@ha
  ld 3, pair+8@got@l(3)
  ld 3, 0(3)
  blr
.size load_got16_addend, .-load_got16_addend

.section .note.GNU-stack,"",@progbits
