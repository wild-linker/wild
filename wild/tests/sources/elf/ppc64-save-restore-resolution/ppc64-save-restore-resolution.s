//#AbstractConfig:base
//#Arch:ppc64le
//#Compiler:clang
//#LinkArgs:-no-pie -z now
//#RunEnabled:false

//#Config:object:base
//#Mode:static
//#Object:provider.s
//#ExpectSym:_savegpr0_14 section=.provided
//#ExpectSym:_savegpr0_15 section=.text

//#Config:shared:base
//#Mode:dynamic
# ELFv2 §5.1.2 requires hidden helpers. Use ld to build a DSO that exports one.
//#SoSingleLinker:ld
//#NoDynSym:_savegpr0_14
//#Shared:provider.s
//#ExpectSym:_savegpr0_14 section=.text

.abiversion 2
.text
.globl _start
.type _start, @function
_start:
  mflr 0
  bl _savegpr0_14
  stdu 1, -208(1)
  blr
.size _start, .-_start

.section .note.GNU-stack,"",@progbits
