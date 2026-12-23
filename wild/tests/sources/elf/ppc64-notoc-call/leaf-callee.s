.abiversion 2

.text

# Doesn't use r2 and has no `.localentry`, so there's a single entry point.
.globl add_one
.type add_one, @function
add_one:
  addi 3, 3, 1
  blr
.size add_one, .-add_one
