.abiversion 2

.text

# Marked as not preserving r2, like code for POWER10 is.
.globl scratch_r2
.type scratch_r2, @function
scratch_r2:
  .localentry scratch_r2, 1
  li 2, -1
  blr
.size scratch_r2, .-scratch_r2
