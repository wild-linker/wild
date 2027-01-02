.abiversion 2
.machine power9

.text

# Doesn't maintain r2 and isn't assembled for POWER10, so the tail call uses
# R_PPC64_REL24_P9NOTOC.
.globl call_add_one
.type call_add_one, @function
call_add_one:
  .localentry call_add_one, 1
  b add_one@notoc
.size call_add_one, .-call_add_one
