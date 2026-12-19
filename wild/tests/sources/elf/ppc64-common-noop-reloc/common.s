.abiversion 2

.comm used_common, 8, 8
.comm unused_common, 8, 8

.text

.globl store_and_load
.type store_and_load, @function
store_and_load:
  addis 2, 12, .TOC.-store_and_load@ha
  addi 2, 2, .TOC.-store_and_load@l
  .localentry store_and_load, .-store_and_load
# Only referenced by a no-op relocation.
  .reloc ., R_PPC64_NONE, unused_common
  nop
# Referenced by two no-op relocations, then for real. Each is on its own instruction so that the
# relocations are in this order.
  .reloc ., R_PPC64_NONE, used_common
  nop
  .reloc ., R_PPC64_NONE, used_common
  nop
  addis 4, 2, used_common@toc@ha
  addi 4, 4, used_common@toc@l
  li 3, 42
  std 3, 0(4)
  ld 3, 0(4)
  blr
.size store_and_load, .-store_and_load

.section .note.GNU-stack,"",@progbits
