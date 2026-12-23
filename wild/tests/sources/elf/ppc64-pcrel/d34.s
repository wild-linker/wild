.abiversion 2
.machine power10

.text

# R_PPC64_D34
.globl load_d34
.type load_d34, @function
load_d34:
  pli 3, 0
  .reloc .-8, R_PPC64_D34, payload
  ld 3, 0(3)
  blr
.size load_d34, .-load_d34

# R_PPC64_D34_LO
.globl load_d34_lo
.type load_d34_lo, @function
load_d34_lo:
  pli 3, 0
  .reloc .-8, R_PPC64_D34_LO, payload
  ld 3, 0(3)
  blr
.size load_d34_lo, .-load_d34_lo

.section .note.GNU-stack,"",@progbits
