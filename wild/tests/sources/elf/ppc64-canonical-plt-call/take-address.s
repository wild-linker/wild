.abiversion 2

.text

# Computes the address of `twice` as an offset from the TOC pointer, rather than loading it from a
# GOT entry.
.globl take_address
.type take_address, @function
take_address:
0:
  addis 2, 12, .TOC.-0b@ha
  addi 2, 2, .TOC.-0b@l
  .localentry take_address, .-take_address
  addis 3, 2, twice@toc@ha
  addi 3, 3, twice@toc@l
  blr
.size take_address, .-take_address
