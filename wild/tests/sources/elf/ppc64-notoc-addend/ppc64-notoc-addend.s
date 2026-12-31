//#AbstractConfig:default
//#Arch:ppc64le
//#Compiler:clang
//#LinkerDriver:gcc
//#LinkArgs:-pie
//#DiffEnabled:false

//#Config:direct:default
//#Object:callee.s

// We don't support this case, make sure we error.
//#Config:shared:default
//#Shared:callee.s
//#ReferenceLinkers:
//#ExpectErrorWild:R_PPC64_REL24_NOTOC.*non-zero addend 4

.abiversion 2
.machine power10

.text
.globl main
.type main, @function
main:
  .localentry main, 1
  li 3, 41
  # Skip the first instruction of the callee. Applying the addend to the PLT
  # entry instead would branch into the second word of the pld.
  b callee+4@notoc
.size main, .-main

.section .note.GNU-stack,"",@progbits
