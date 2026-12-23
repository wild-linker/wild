.abiversion 2

.text

# A local-entry value of 1 says that this function has a single entry point and doesn't preserve
# r2. Functions that are compiled for POWER10 and address their data PC-relatively are like this.
.globl clobber_toc
.type clobber_toc, @function
clobber_toc:
  .localentry clobber_toc, 1
  li 2, 0
  li 3, 42
  blr
.size clobber_toc, .-clobber_toc

.section .note.GNU-stack,"",@progbits
