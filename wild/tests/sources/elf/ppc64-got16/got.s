.abiversion 2

.text

# R_PPC64_GOT16_HA + R_PPC64_GOT16_LO_DS
.globl load_got16_ha_lo_ds
.type load_got16_ha_lo_ds, @function
load_got16_ha_lo_ds:
  addis 2, 12, .TOC.-load_got16_ha_lo_ds@ha
  addi 2, 2, .TOC.-load_got16_ha_lo_ds@l
  .localentry load_got16_ha_lo_ds, .-load_got16_ha_lo_ds
  addis 3, 2, payload@got@ha
  ld 3, payload@got@l(3)
  ld 3, 0(3)
  blr
.size load_got16_ha_lo_ds, .-load_got16_ha_lo_ds

# R_PPC64_GOT16_HI + R_PPC64_GOT16_LO. `lis` + `ori` builds the sign-extended 32-bit offset without
# needing the high-adjusted half, so this works wherever the linker places the TOC base.
.globl load_got16_hi_lo
.type load_got16_hi_lo, @function
load_got16_hi_lo:
  addis 2, 12, .TOC.-load_got16_hi_lo@ha
  addi 2, 2, .TOC.-load_got16_hi_lo@l
  .localentry load_got16_hi_lo, .-load_got16_hi_lo
  lis 3, payload@got@h
  ori 3, 3, payload@got@l
  ldx 3, 2, 3
  ld 3, 0(3)
  blr
.size load_got16_hi_lo, .-load_got16_hi_lo

# R_PPC64_GOT16_DS
.globl load_got16_ds
.type load_got16_ds, @function
load_got16_ds:
  addis 2, 12, .TOC.-load_got16_ds@ha
  addi 2, 2, .TOC.-load_got16_ds@l
  .localentry load_got16_ds, .-load_got16_ds
  ld 3, payload@got(2)
  ld 3, 0(3)
  blr
.size load_got16_ds, .-load_got16_ds

# R_PPC64_GOT16
.globl load_got16
.type load_got16, @function
load_got16:
  addis 2, 12, .TOC.-load_got16@ha
  addi 2, 2, .TOC.-load_got16@l
  .localentry load_got16, .-load_got16
  addi 3, 2, payload@got
  ld 3, 0(3)
  ld 3, 0(3)
  blr
.size load_got16, .-load_got16

.section .note.GNU-stack,"",@progbits
